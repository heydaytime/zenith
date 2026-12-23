use crate::frame::{Ring, TIMER_SLOP_MS};

pub const REFRESH_RATES: [f32; 14] = [
    30.0, 48.0, 50.0, 60.0, 72.0, 75.0, 90.0, 100.0, 120.0, 144.0, 165.0, 180.0, 240.0, 360.0,
];

const WINDOW: usize = 120;
const MIN_SAMPLES: usize = 30;
const SHARE: f32 = 0.25;
const SNAP_TOLERANCE: f32 = 0.04;
const SLOWER_AFTER_MS: f64 = 10_000.0;
const DEFAULT_INTERVAL_MS: f32 = 1000.0 / 60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refresh {
    intervals: Ring<WINDOW>,
    interval_ms: f32,
    slower_since_ms: Option<f64>,
}

impl Default for Refresh {
    fn default() -> Self {
        Self {
            intervals: Ring::default(),
            interval_ms: DEFAULT_INTERVAL_MS,
            slower_since_ms: None,
        }
    }
}

fn snap(interval_ms: f32) -> f32 {
    REFRESH_RATES
        .iter()
        .map(|rate| 1000.0 / rate)
        .find(|candidate| ((interval_ms - candidate) / candidate).abs() <= SNAP_TOLERANCE)
        .unwrap_or(interval_ms)
}

impl Refresh {
    pub fn interval_ms(&self) -> f32 {
        self.interval_ms
    }

    pub fn pace_ms(&self) -> f32 {
        if self.intervals.len() < MIN_SAMPLES {
            return self.interval_ms;
        }
        let (sum, count) = self
            .intervals
            .values()
            .iter()
            .filter(|interval| (**interval - self.interval_ms).abs() <= TIMER_SLOP_MS)
            .fold((0.0, 0.0), |(sum, count), interval| {
                (sum + interval, count + 1.0)
            });
        if count > 0.0 {
            sum / count
        } else {
            self.interval_ms
        }
    }

    pub fn rate_hz(&self) -> f32 {
        1000.0 / self.interval_ms
    }

    pub fn observe(&mut self, now_ms: f64, interval_ms: f32, may_slow: bool) {
        self.intervals.push(interval_ms);
        if self.intervals.len() < MIN_SAMPLES {
            return;
        }
        let Some(low) = self.intervals.percentile(SHARE) else {
            return;
        };
        let measured = snap(low);
        if measured < self.interval_ms * (1.0 - SNAP_TOLERANCE) {
            self.interval_ms = measured;
            self.slower_since_ms = None;
        } else if may_slow && measured > self.interval_ms * (1.0 + SNAP_TOLERANCE) {
            let since = *self.slower_since_ms.get_or_insert(now_ms);
            if now_ms - since >= SLOWER_AFTER_MS {
                self.interval_ms = measured;
                self.slower_since_ms = None;
            }
        } else {
            self.slower_since_ms = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(refresh: &mut Refresh, start_ms: f64, interval_ms: f32, frames: usize) -> f64 {
        let mut now = start_ms;
        for _ in 0..frames {
            now += f64::from(interval_ms);
            refresh.observe(now, interval_ms, true);
        }
        now
    }

    #[test]
    fn learns_the_display_rate_from_frame_timestamps() {
        let cases = [
            (16.7, 60.0),
            (8.33, 120.0),
            (6.94, 144.0),
            (4.17, 240.0),
            (11.1, 90.0),
        ];
        for (interval, rate) in cases {
            let mut refresh = Refresh::default();
            feed(&mut refresh, 0.0, interval, 60);
            assert!(
                (refresh.rate_hz() - rate).abs() < 0.5,
                "{interval} ms read as {}",
                refresh.rate_hz()
            );
        }
    }

    #[test]
    fn missed_refreshes_do_not_lower_the_learned_rate() {
        let mut refresh = Refresh::default();
        let mut now = feed(&mut refresh, 0.0, 8.33, 60);
        for frame in 0..600 {
            let interval = if frame % 3 == 0 { 8.33 } else { 16.67 };
            now += f64::from(interval);
            refresh.observe(now, interval, true);
        }
        assert!((refresh.rate_hz() - 120.0).abs() < 0.5);
    }

    #[test]
    fn a_slower_cadence_the_frames_cause_is_not_a_slower_display() {
        let mut refresh = Refresh::default();
        let mut now = feed(&mut refresh, 0.0, 16.67, 60);
        for _ in 0..1200 {
            now += 33.33;
            refresh.observe(now, 33.33, false);
        }
        assert!((refresh.rate_hz() - 60.0).abs() < 0.5);
    }

    #[test]
    fn a_slower_display_is_adopted_only_after_ten_seconds() {
        let mut refresh = Refresh::default();
        let now = feed(&mut refresh, 0.0, 8.33, 60);
        let now = feed(&mut refresh, now, 16.67, 400);
        assert!((refresh.rate_hz() - 120.0).abs() < 0.5);
        feed(&mut refresh, now, 16.67, 400);
        assert!((refresh.rate_hz() - 60.0).abs() < 0.5);
    }
}
