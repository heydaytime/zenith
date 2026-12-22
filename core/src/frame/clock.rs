#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTime {
    pub seconds: f64,
    pub dt: f32,
    pub index: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameClock {
    last_ms: Option<f64>,
    max_dt: f32,
    frames: u64,
    time: FrameTime,
}

impl Default for FrameClock {
    fn default() -> Self {
        Self {
            last_ms: None,
            max_dt: 0.1,
            frames: 0,
            time: FrameTime::default(),
        }
    }
}

impl FrameClock {
    pub fn tick(&mut self, now_ms: f64) -> FrameTime {
        let elapsed = self
            .last_ms
            .map_or(0.0, |last| ((now_ms - last) / 1000.0).max(0.0));
        self.last_ms = Some(now_ms);
        self.advance(elapsed as f32)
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

    #[test]
    fn tick_measures_elapsed_and_clamps_stalls() {
        let mut clock = FrameClock::default();
        assert!(clock.tick(1000.0).dt.abs() < f32::EPSILON);
        assert!((clock.tick(1016.0).dt - 0.016).abs() < 1e-6);
        assert!((clock.tick(5000.0).dt - 0.1).abs() < 1e-6);
        assert_eq!(clock.time().index, 2);
    }
}
