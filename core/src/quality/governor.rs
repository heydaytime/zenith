use super::refresh::Refresh;
use super::{Quality, QualityMode};
use crate::frame::Ring;

const GAP_MS: f32 = 250.0;
const WARMUP_FRAMES: u32 = 10;
const WARMUP_MS: f64 = 1000.0;
const HEADROOM: f32 = 0.75;
const LATE: f32 = 0.9;
const MISS_FACTOR: f32 = 1.5;
const SETTLE_MS: f64 = 300.0;
const GPU_WINDOW: usize = 30;
const MIN_GPU_SAMPLES: usize = 12;
const SLOW_GPU_SAMPLES: usize = 3;
const SLOW_GPU_MS: f64 = 500.0;
const MISSES_TO_LOWER: usize = 5;
const MISSES_OVER_BUDGET: usize = 2;
const MISS_WINDOW_MS: f64 = 1000.0;
const MISS_GPU_SHARE: f32 = 0.6;
const CALM_TO_RAISE_MS: f64 = 2000.0;
const PROBE_CALM_MS: f64 = 10_000.0;
const TIMED_PROBE_CALM_MS: f64 = 30_000.0;
const RAISE_FIT: f32 = 0.9;
const CLOSE_FIT: f32 = 0.85;
const DEFAULT_STEP_COST: f32 = 1.4;
const PUMP_WINDOW_MS: f64 = 5000.0;
const FIRST_BACKOFF_MS: f64 = 20_000.0;
const MAX_BACKOFF_MS: f64 = 240_000.0;
const LEVELS: usize = Quality::ALL.len();

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameSample {
    pub now_ms: f64,
    pub gpu_ms: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GovernorState {
    pub mode: QualityMode,
    pub level: Quality,
    pub refresh_hz: f32,
    pub budget_ms: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    upper: Quality,
    cost: f32,
    from_upper: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Governor {
    mode: QualityMode,
    level: Quality,
    refresh: Refresh,
    gpu: Ring<GPU_WINDOW>,
    gpu_since_ms: f64,
    timing: bool,
    misses: [f64; MISSES_TO_LOWER],
    miss_head: usize,
    last_ms: Option<f64>,
    gap: bool,
    active_ms: f64,
    resumed_ms: f64,
    frames: u32,
    changed_ms: f64,
    raised_ms: Option<f64>,
    pressure_ms: f64,
    step_cost: [Option<f32>; LEVELS],
    step: Option<Step>,
    blocked_until: [f64; LEVELS],
    backoff_ms: [f64; LEVELS],
}

impl Governor {
    pub fn new(first: Quality) -> Self {
        Self {
            mode: QualityMode::Auto,
            level: first,
            refresh: Refresh::default(),
            gpu: Ring::default(),
            gpu_since_ms: 0.0,
            timing: false,
            misses: [f64::NEG_INFINITY; MISSES_TO_LOWER],
            miss_head: 0,
            last_ms: None,
            gap: false,
            active_ms: 0.0,
            resumed_ms: 0.0,
            frames: 0,
            changed_ms: 0.0,
            raised_ms: None,
            pressure_ms: 0.0,
            step_cost: [None; LEVELS],
            step: None,
            blocked_until: [f64::NEG_INFINITY; LEVELS],
            backoff_ms: [0.0; LEVELS],
        }
    }

    pub fn level(&self) -> Quality {
        self.level
    }

    pub fn state(&self) -> GovernorState {
        GovernorState {
            mode: self.mode,
            level: self.level,
            refresh_hz: self.refresh.rate_hz(),
            budget_ms: self.budget_ms(),
        }
    }

    pub fn pace_ms(&self) -> f32 {
        self.refresh.pace_ms()
    }

    pub fn budget_ms(&self) -> f32 {
        self.refresh.interval_ms() * HEADROOM
    }

    pub fn set_mode(&mut self, mode: QualityMode) -> Quality {
        self.mode = mode;
        if let QualityMode::Pinned(level) = mode {
            self.level = level;
        }
        self.restart();
        self.level
    }

    pub fn restart(&mut self) {
        self.resume();
        self.raised_ms = None;
        self.changed_ms = self.active_ms;
        self.pressure_ms = self.active_ms;
    }

    pub fn rest(&mut self) {
        self.last_ms = None;
        self.resume();
    }

    fn resume(&mut self) {
        self.frames = 0;
        self.resumed_ms = self.active_ms;
        self.forget();
        self.step = None;
    }

    fn forget(&mut self) {
        self.gpu.clear();
        self.gpu_since_ms = self.active_ms;
        self.misses = [f64::NEG_INFINITY; MISSES_TO_LOWER];
    }

    pub fn observe(&mut self, sample: FrameSample) -> Option<Quality> {
        let last = self.last_ms.replace(sample.now_ms)?;
        let interval = (sample.now_ms - last) as f32;
        let gap = interval > GAP_MS;
        let paused = gap && !std::mem::replace(&mut self.gap, gap);
        if interval <= 0.0 || paused {
            self.resume();
            return None;
        }
        self.active_ms += f64::from(interval);
        let now = self.active_ms;
        let lowest = self.level == Quality::Minimum;
        let may_slow = match self.gpu_median() {
            Some(median) => lowest || median <= self.budget_ms(),
            None => self.mode != QualityMode::Auto || (lowest && !self.timing),
        };
        self.refresh.observe(now, interval, may_slow);
        self.frames = self.frames.saturating_add(1);
        if self.frames <= WARMUP_FRAMES && now - self.resumed_ms < WARMUP_MS {
            return None;
        }
        if let Some(gpu) = sample.gpu_ms {
            self.timing = true;
            self.gpu.push(gpu);
        }
        if self.mode != QualityMode::Auto {
            return None;
        }
        if now - self.changed_ms < SETTLE_MS {
            return None;
        }
        if interval > self.refresh.interval_ms() * MISS_FACTOR {
            self.misses[self.miss_head] = now;
            self.miss_head = (self.miss_head + 1) % MISSES_TO_LOWER;
        }
        if let Some((raised, at)) = self.raised_ms.map(|at| (self.level, at))
            && now - at >= PUMP_WINDOW_MS
        {
            self.backoff_ms[raised.index()] = 0.0;
            self.raised_ms = None;
        }
        let budget = self.budget_ms();
        let gpu = self.gpu_median();
        if let (Some(step), Some(median)) = (self.step, gpu) {
            let (upper, lower) = if step.from_upper {
                (step.cost, median)
            } else {
                (median, step.cost)
            };
            self.step_cost[step.upper.index()] = Some((upper / lower.max(0.01)).clamp(1.0, 4.0));
            self.step = None;
        }
        let window = MISS_WINDOW_MS.max(f64::from(interval) * MISSES_TO_LOWER as f64);
        let misses = self.misses.iter().filter(|at| now - **at <= window).count();
        let missing = misses == MISSES_TO_LOWER;
        if misses >= MISSES_OVER_BUDGET {
            self.pressure_ms = now;
        }
        let slow = match gpu {
            Some(median) => {
                median > self.refresh.interval_ms() * LATE
                    || (median > budget && misses >= MISSES_OVER_BUDGET)
                    || (median > budget * MISS_GPU_SHARE && missing)
            }
            None => !self.timing && missing,
        };
        if slow {
            self.pressure_ms = now;
            return self.lower(now, gpu);
        }
        self.raise(now, gpu, budget)
    }

    fn gpu_median(&self) -> Option<f32> {
        let slow =
            self.gpu.len() >= SLOW_GPU_SAMPLES && self.active_ms - self.gpu_since_ms >= SLOW_GPU_MS;
        if slow || self.gpu.len() >= MIN_GPU_SAMPLES {
            self.gpu.percentile(0.5)
        } else {
            None
        }
    }

    fn lower(&mut self, now: f64, gpu: Option<f32>) -> Option<Quality> {
        let next = self.level.lower()?;
        if self.raised_ms.is_some_and(|at| now - at < PUMP_WINDOW_MS) {
            let index = self.level.index();
            let backoff = self.backoff_ms[index].max(FIRST_BACKOFF_MS);
            self.blocked_until[index] = now + backoff;
            self.backoff_ms[index] = (backoff * 2.0).min(MAX_BACKOFF_MS);
        }
        self.step = gpu.map(|cost| Step {
            upper: self.level,
            cost,
            from_upper: true,
        });
        self.raised_ms = None;
        Some(self.change(next, now))
    }

    fn raise(&mut self, now: f64, gpu: Option<f32>, budget: f32) -> Option<Quality> {
        let next = self.level.higher()?;
        let calm = now - self.pressure_ms.max(self.changed_ms);
        if now < self.blocked_until[next.index()] {
            return None;
        }
        let fits = match gpu {
            Some(median) => {
                let cost = self.step_cost[next.index()];
                let expected = median * cost.unwrap_or(DEFAULT_STEP_COST);
                (calm >= CALM_TO_RAISE_MS && expected <= budget * RAISE_FIT)
                    || (calm >= PROBE_CALM_MS
                        && (cost.is_none() || expected <= self.refresh.interval_ms() * CLOSE_FIT))
                    || (calm >= TIMED_PROBE_CALM_MS && median <= budget * RAISE_FIT)
            }
            None => !self.timing && calm >= PROBE_CALM_MS,
        };
        if !fits {
            return None;
        }
        self.step = gpu.map(|cost| Step {
            upper: next,
            cost,
            from_upper: false,
        });
        self.raised_ms = Some(now);
        Some(self.change(next, now))
    }

    fn change(&mut self, level: Quality, now: f64) -> Quality {
        self.level = level;
        self.changed_ms = now;
        self.forget();
        level
    }
}

#[cfg(test)]
mod tests;
