use zenith_core::camera::OrbitPose;
use zenith_core::glam::Vec3;

pub const REEL_COUNT: u32 = 1 << 22;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    pub at: f32,
    pub command: &'static str,
    pub values: &'static [f32],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub name: &'static str,
    pub start: f32,
    pub shape: u32,
    pub pose: OrbitPose,
}

const fn pose(yaw: f32, pitch: f32, distance: f32, target: Vec3) -> OrbitPose {
    OrbitPose {
        target,
        distance,
        yaw,
        pitch,
    }
}

const fn cue(at: f32, command: &'static str, values: &'static [f32]) -> Cue {
    Cue {
        at,
        command,
        values,
    }
}

pub const LENGTH: f32 = 40.0;

pub const SHOTS: [Shot; 5] = [
    Shot {
        name: "establish",
        start: 0.0,
        shape: 0,
        pose: pose(0.2, 0.52, 24.0, Vec3::ZERO),
    },
    Shot {
        name: "push",
        start: 8.0,
        shape: 0,
        pose: pose(0.75, 0.4, 13.5, Vec3::ZERO),
    },
    Shot {
        name: "morph",
        start: 16.0,
        shape: 0,
        pose: pose(1.35, 0.14, 3.4, Vec3::new(1.5, 0.0, 1.1)),
    },
    Shot {
        name: "burst",
        start: 28.0,
        shape: 0,
        pose: pose(1.9, 0.34, 15.0, Vec3::ZERO),
    },
    Shot {
        name: "pull-out",
        start: 34.0,
        shape: 0,
        pose: pose(2.3, 0.46, 17.0, Vec3::ZERO),
    },
];

pub const CUES: [Cue; 12] = [
    cue(0.0, "fly", &[0.75, 0.4, 13.5, 8.0]),
    cue(8.0, "fly", &[1.35, 0.14, 3.4, 7.5, 1.5, 0.0, 1.1]),
    cue(16.0, "fly", &[1.9, 0.34, 15.0, 4.0]),
    cue(16.0, "morph", &[3.5]),
    cue(16.5, "shape", &[3.0]),
    cue(23.0, "shape", &[0.0]),
    cue(28.0, "trails", &[0.82]),
    cue(28.0, "fly", &[2.3, 0.46, 17.0, 6.0]),
    cue(28.3, "burst", &[1.2]),
    cue(31.5, "trails", &[0.6]),
    cue(34.0, "trails", &[0.0]),
    cue(34.0, "fly", &[2.9, 0.95, 42.0, 6.0]),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reel {
    clock: f32,
    next: usize,
}

impl Reel {
    pub fn starting(shot: usize) -> Self {
        let clock = SHOTS[shot].start;
        Self {
            clock,
            next: CUES.iter().take_while(|cue| cue.at < clock).count(),
        }
    }

    pub fn due(&mut self) -> &'static [Cue] {
        let first = self.next;
        while self.next < CUES.len() && CUES[self.next].at <= self.clock {
            self.next += 1;
        }
        &CUES[first..self.next]
    }

    pub fn advance(&mut self, dt: f32) {
        self.clock += dt;
    }

    pub fn finished(&self) -> bool {
        self.clock >= LENGTH
    }

    pub fn progress(&self) -> [f32; 4] {
        let shot = SHOTS
            .iter()
            .rposition(|shot| shot.start <= self.clock)
            .unwrap_or(0);
        let end = SHOTS.get(shot + 1).map_or(LENGTH, |next| next.start);
        let start = SHOTS[shot].start;
        let progress = ((self.clock - start) / (end - start)).clamp(0.0, 1.0);
        [shot as f32, progress, self.clock, LENGTH]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flights_before(start: f32) -> Option<&'static Cue> {
        CUES.iter()
            .rev()
            .find(|cue| cue.command == "fly" && cue.at < start)
    }

    #[test]
    fn every_shot_opens_where_the_one_before_it_lands() {
        for shot in &SHOTS[1..] {
            let flight = flights_before(shot.start).unwrap();
            let values = flight.values;
            assert!(flight.at + values[3] <= shot.start, "{}", shot.name);
            let target = match values {
                [_, _, _, _, x, y, z] => Vec3::new(*x, *y, *z),
                _ => Vec3::ZERO,
            };
            assert_eq!(
                (values[0], values[1], values[2], target),
                (
                    shot.pose.yaw,
                    shot.pose.pitch,
                    shot.pose.distance,
                    shot.pose.target
                ),
                "{}",
                shot.name
            );
        }
    }

    #[test]
    fn cues_run_in_order_within_the_reel() {
        assert!(CUES.windows(2).all(|pair| pair[0].at <= pair[1].at));
        assert!(CUES.iter().all(|cue| cue.at < LENGTH));
        assert!(SHOTS.windows(2).all(|pair| pair[0].start < pair[1].start));
    }

    #[test]
    fn a_shot_plays_its_own_cues_once_and_reports_progress() {
        let mut reel = Reel::starting(3);
        let first = reel.due();
        assert_eq!(
            first.iter().map(|cue| cue.command).collect::<Vec<_>>(),
            ["trails", "fly"]
        );
        assert_eq!(reel.due(), []);
        reel.advance(0.3);
        assert_eq!(reel.due()[0].command, "burst");
        let [shot, progress, clock, length] = reel.progress();
        assert_eq!((shot, length), (3.0, LENGTH));
        assert!((progress - 0.05).abs() < 1.0e-5 && (clock - 28.3).abs() < 1.0e-5);
        reel.advance(12.0);
        assert_eq!(reel.due().len(), 3);
        assert!(reel.finished());
    }
}
