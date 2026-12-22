const STEP_ROUNDING: f64 = 1.0e-4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepClock {
    step: f64,
    max_steps: u32,
    accumulator: f64,
    taken: u64,
}

impl StepClock {
    pub fn new(step: f32, max_steps: u32) -> Self {
        Self {
            step: f64::from(step.max(1.0e-4)),
            max_steps: max_steps.max(1),
            accumulator: 0.0,
            taken: 0,
        }
    }

    pub fn step(&self) -> f32 {
        self.step as f32
    }

    pub fn taken(&self) -> u64 {
        self.taken
    }

    pub fn restart(&mut self) {
        self.accumulator = 0.0;
        self.taken = 0;
    }

    pub fn advance(&mut self, dt: f32) -> u32 {
        self.accumulator += f64::from(dt.max(0.0));
        let due = (self.accumulator / self.step + STEP_ROUNDING).floor();
        let steps = due.min(f64::from(self.max_steps)) as u32;
        self.accumulator = (self.accumulator - f64::from(steps) * self.step).clamp(0.0, self.step);
        self.taken += u64::from(steps);
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixty_hertz_frames_take_two_half_steps_every_frame() {
        let mut clock = StepClock::new(1.0 / 120.0, 4);
        let steps: Vec<u32> = (0..600).map(|_| clock.advance(1.0 / 60.0)).collect();
        assert!(steps.iter().all(|steps| *steps == 2));
        assert_eq!(clock.taken(), 1200);
    }

    #[test]
    fn fast_displays_alternate_and_stalls_are_capped() {
        let mut clock = StepClock::new(1.0 / 60.0, 3);
        let pattern: Vec<u32> = (0..4).map(|_| clock.advance(1.0 / 120.0)).collect();
        assert_eq!(pattern, [0, 1, 0, 1]);
        assert_eq!(clock.advance(1.0), 3);
        assert_eq!(clock.advance(0.0), 1);
        clock.restart();
        assert_eq!(clock.taken(), 0);
        assert_eq!(clock.advance(1.0 / 120.0), 0);
    }
}
