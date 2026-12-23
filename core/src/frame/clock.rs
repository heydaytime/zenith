pub(crate) const TIMER_SLOP_MS: f32 = 1.5;
const CATCH_UP: f64 = 0.1;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTime {
    pub seconds: f64,
    pub dt: f32,
    pub index: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameClock {
    shown_ms: Option<f64>,
    max_dt: f32,
    frames: u64,
    time: FrameTime,
}

impl Default for FrameClock {
    fn default() -> Self {
        Self {
            shown_ms: None,
            max_dt: 0.1,
            frames: 0,
            time: FrameTime::default(),
        }
    }
}

fn on_the_beat(elapsed_ms: f64, pace_ms: f64) -> f64 {
    let beats = (elapsed_ms / pace_ms).round().max(1.0) * pace_ms;
    let late = elapsed_ms - beats;
    if late.abs() <= f64::from(TIMER_SLOP_MS) {
        beats + late * CATCH_UP
    } else {
        elapsed_ms
    }
}

impl FrameClock {
    pub fn tick(&mut self, now_ms: f64) -> FrameTime {
        self.step(now_ms, |elapsed_ms| elapsed_ms)
    }

    pub fn tick_paced(&mut self, now_ms: f64, pace_ms: f32) -> FrameTime {
        self.step(now_ms, |elapsed_ms| {
            on_the_beat(elapsed_ms, f64::from(pace_ms))
        })
    }

    fn step(&mut self, now_ms: f64, measured: impl Fn(f64) -> f64) -> FrameTime {
        let elapsed = self
            .shown_ms
            .map_or(0.0, |shown| measured(now_ms - shown).max(0.0));
        self.shown_ms = Some(self.shown_ms.map_or(now_ms, |shown| shown + elapsed));
        self.advance((elapsed / 1000.0) as f32)
    }

    pub fn advance(&mut self, dt: f32) -> FrameTime {
        let dt = dt.min(self.max_dt);
        self.time = FrameTime {
            seconds: self.time.seconds + f64::from(dt),
            dt,
            index: self.frames,
        };
        self.frames += 1;
        self.time
    }

    pub fn time(&self) -> FrameTime {
        self.time
    }

    pub fn interval_ms(&self) -> f32 {
        self.time.dt * 1000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quality::Refresh;

    #[test]
    fn tick_measures_elapsed_and_clamps_stalls() {
        let mut clock = FrameClock::default();
        assert!(clock.tick(1000.0).dt.abs() < f32::EPSILON);
        assert!((clock.tick(1016.0).dt - 0.016).abs() < 1e-6);
        assert!((clock.tick(1027.0).dt - 0.011).abs() < 1e-6);
        assert!((clock.tick(5000.0).dt - 0.1).abs() < 1e-6);
        assert_eq!(clock.time().index, 3);
    }

    #[test]
    fn rounded_timestamps_give_even_steps_and_lose_no_time() {
        for (rate, missed) in [
            (59.94, 0),
            (60.0, 7),
            (70.0, 0),
            (120.0, 7),
            (144.0, 5),
            (240.0, 0),
        ] {
            let interval = 1000.0 / rate;
            let mut clock = FrameClock::default();
            let mut refresh = Refresh::default();
            let (mut now, mut stamp) = (0.37_f64, 0.0_f64);
            let (mut worst, mut shown, mut real) = (0.0_f64, 0.0, 0.0);
            for frame in 1..=2000 {
                let step = interval
                    * if missed > 0 && frame % missed == 0 {
                        2.0
                    } else {
                        1.0
                    };
                now += step;
                let previous = std::mem::replace(&mut stamp, now.floor());
                refresh.observe(now, (stamp - previous) as f32, true);
                let dt = f64::from(clock.tick_paced(stamp, refresh.pace_ms()).dt) * 1000.0;
                if frame > 200 {
                    worst = worst.max((dt - step).abs());
                    shown += dt;
                    real += step;
                }
            }
            assert!(worst < 0.12, "{rate} Hz stepped {worst} ms off the beat");
            assert!(
                (shown - real).abs() < 1.5,
                "{rate} Hz lost {} ms",
                real - shown
            );
        }
    }
}
