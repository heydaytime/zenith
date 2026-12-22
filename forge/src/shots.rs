use std::f32::consts::PI;

use zenith_core::camera::OrbitPose;
use zenith_core::glam::Vec3;

use crate::set::{HERO, radial};

pub const FRONT: f32 = 150.0 * PI / 180.0;
pub const BACK: f32 = FRONT - PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Track {
    Line { from: Vec3, to: Vec3 },
    Arc { from: Vec3, to: Vec3 },
}

impl Track {
    fn at(&self, t: f32) -> Vec3 {
        match *self {
            Self::Line { from, to } => from.lerp(to, t),
            Self::Arc { from, to } => {
                let blended = from.lerp(to, t);
                radial(blended.x) * blended.y + Vec3::Y * blended.z
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub target: Vec3,
    pub fov_degrees: f32,
    pub focus: Option<f32>,
    pub f_stop: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub name: &'static str,
    pub seconds: f32,
    pub world: f32,
    pub eye: Track,
    pub from: Lens,
    pub to: Lens,
    pub ease: f32,
    pub pull: (f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov_y: f32,
    pub focus: f32,
    pub f_stop: f32,
}

impl Pose {
    pub fn orbit(&self) -> OrbitPose {
        let offset = self.eye - self.target;
        let distance = offset.length().max(1.0e-3);
        OrbitPose {
            target: self.target,
            distance,
            yaw: offset.x.atan2(offset.z),
            pitch: (offset.y / distance).clamp(-1.0, 1.0).asin(),
        }
    }
}

fn smootherstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (6.0 * t - 15.0) + 10.0)
}

fn window(t: f32, (start, end): (f32, f32)) -> f32 {
    smootherstep((t - start) / (end - start).max(1.0e-4))
}

fn arc(angle: f32, radius: f32, height: f32) -> Vec3 {
    Vec3::new(angle, radius, height)
}

fn around(angle: f32, radius: f32, height: f32) -> Vec3 {
    radial(angle) * radius + Vec3::Y * height
}

const HELMET: Vec3 = Vec3::new(HERO.x, HERO.y + 0.05, HERO.z);

pub fn shots() -> [Shot; 6] {
    let side = radial(FRONT + PI * 0.5);
    [
        Shot {
            name: "push",
            seconds: 9.0,
            world: 4.0,
            eye: Track::Arc {
                from: arc(FRONT + 0.22, 6.4, 2.5),
                to: arc(FRONT + 0.06, 2.35, 2.2),
            },
            from: Lens {
                target: HELMET + Vec3::Y * 0.25,
                fov_degrees: 34.0,
                focus: None,
                f_stop: 2.4,
            },
            to: Lens {
                target: HELMET,
                fov_degrees: 27.0,
                focus: None,
                f_stop: 1.4,
            },
            ease: 0.85,
            pull: (0.0, 1.0),
        },
        Shot {
            name: "rack",
            seconds: 8.0,
            world: 21.0,
            eye: Track::Arc {
                from: arc(FRONT - 0.62, 3.05, 1.45),
                to: arc(FRONT - 0.5, 2.85, 1.6),
            },
            from: Lens {
                target: HELMET,
                fov_degrees: 30.0,
                focus: Some(1.05),
                f_stop: 1.4,
            },
            to: Lens {
                target: HELMET,
                fov_degrees: 28.0,
                focus: None,
                f_stop: 1.4,
            },
            ease: 1.0,
            pull: (0.3, 0.62),
        },
        Shot {
            name: "track",
            seconds: 9.0,
            world: 37.0,
            eye: Track::Line {
                from: around(FRONT, 6.2, 0.32) - side * 4.5,
                to: around(FRONT, 5.6, 0.36) + side * 4.5,
            },
            from: Lens {
                target: Vec3::new(0.0, 1.35, 0.0) + side * 0.6,
                fov_degrees: 40.0,
                focus: None,
                f_stop: 2.8,
            },
            to: Lens {
                target: Vec3::new(0.0, 1.45, 0.0) - side * 0.6,
                fov_degrees: 38.0,
                focus: None,
                f_stop: 2.8,
            },
            ease: 0.6,
            pull: (0.0, 1.0),
        },
        Shot {
            name: "rise",
            seconds: 10.0,
            world: 52.0,
            eye: Track::Arc {
                from: arc(FRONT + 0.56, 9.2, 0.55),
                to: arc(FRONT + 0.48, 25.0, 14.5),
            },
            from: Lens {
                target: Vec3::new(0.0, 2.6, 0.0),
                fov_degrees: 42.0,
                focus: None,
                f_stop: 4.0,
            },
            to: Lens {
                target: Vec3::new(0.0, 4.0, 0.0),
                fov_degrees: 54.0,
                focus: None,
                f_stop: 8.0,
            },
            ease: 1.0,
            pull: (0.0, 1.0),
        },
        Shot {
            name: "orbit",
            seconds: 10.0,
            world: 70.0,
            eye: Track::Arc {
                from: arc(FRONT - 0.95, 7.4, 2.5),
                to: arc(FRONT + 1.15, 7.4, 3.0),
            },
            from: Lens {
                target: HELMET + Vec3::Y * 0.15,
                fov_degrees: 36.0,
                focus: None,
                f_stop: 2.8,
            },
            to: Lens {
                target: HELMET + Vec3::Y * 0.15,
                fov_degrees: 36.0,
                focus: None,
                f_stop: 2.8,
            },
            ease: 0.5,
            pull: (0.0, 1.0),
        },
        Shot {
            name: "tilt",
            seconds: 9.0,
            world: 88.0,
            eye: Track::Arc {
                from: arc(FRONT + 0.1, 5.2, 0.8),
                to: arc(FRONT + 0.02, 4.6, 1.5),
            },
            from: Lens {
                target: around(BACK, 10.5, 8.0),
                fov_degrees: 46.0,
                focus: Some(15.0),
                f_stop: 4.0,
            },
            to: Lens {
                target: HELMET,
                fov_degrees: 34.0,
                focus: None,
                f_stop: 2.0,
            },
            ease: 1.0,
            pull: (0.15, 0.9),
        },
    ]
}

pub fn evaluate(shot: &Shot, elapsed: f32) -> Pose {
    let t = (elapsed / shot.seconds).clamp(0.0, 1.0);
    let moved = t + (smootherstep(t) - t) * shot.ease;
    let eye = shot.eye.at(moved);
    let pull = window(t, shot.pull);
    let target = shot.from.target.lerp(shot.to.target, moved);
    let hero = eye.distance(HELMET);
    let focus_from = shot.from.focus.unwrap_or(hero);
    let focus_to = shot.to.focus.unwrap_or(hero);
    Pose {
        eye,
        target,
        fov_y: (shot.from.fov_degrees + (shot.to.fov_degrees - shot.from.fov_degrees) * moved)
            .to_radians(),
        focus: focus_from + (focus_to - focus_from) * pull,
        f_stop: shot.from.f_stop + (shot.to.f_stop - shot.from.f_stop) * pull,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shot_lasts_six_to_ten_seconds_and_stays_above_the_floor() {
        for shot in shots() {
            assert!((6.0..=10.0).contains(&shot.seconds), "{}", shot.name);
            for step in 0..=60 {
                let pose = evaluate(&shot, shot.seconds * step as f32 / 60.0);
                assert!(pose.eye.y > 0.2, "{} dips under the floor", shot.name);
                assert!(pose.focus > 0.3, "{} focuses at {}", shot.name, pose.focus);
                assert!(pose.eye.distance(pose.target) > 0.5, "{}", shot.name);
            }
        }
    }

    #[test]
    fn the_push_in_closes_on_the_helmet_and_the_rack_pulls_focus_to_it() {
        let [push, rack, ..] = shots();
        let start = evaluate(&push, 0.0);
        let end = evaluate(&push, push.seconds);
        assert!(end.eye.distance(HELMET) < start.eye.distance(HELMET) * 0.5);
        let before = evaluate(&rack, 0.0);
        let after = evaluate(&rack, rack.seconds);
        assert!((before.focus - 1.05).abs() < 1.0e-4);
        assert!((after.focus - after.eye.distance(HELMET)).abs() < 1.0e-4);
    }

    #[test]
    fn orbit_poses_round_trip_through_the_orbit_controller() {
        let pose = evaluate(&shots()[4], 3.0);
        let orbit = pose.orbit();
        assert!(orbit.eye().distance(pose.eye) < 1.0e-3);
    }
}
