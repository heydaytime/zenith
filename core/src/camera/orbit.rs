use glam::{Vec2, Vec3};

use super::Camera;
use crate::input::InputState;

const ROTATE_RADIANS_PER_PIXEL: f32 = 0.006;
const ZOOM_PER_WHEEL_PIXEL: f32 = 0.0015;
const PITCH_LIMIT: f32 = 1.54;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitPose {
    pub target: Vec3,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
}

impl OrbitPose {
    pub fn eye(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        self.target + Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw) * self.distance
    }

    fn lerp(&self, other: &Self, t: f32) -> Self {
        Self {
            target: self.target.lerp(other.target, t),
            distance: (self.distance.ln() + (other.distance.ln() - self.distance.ln()) * t).exp(),
            yaw: self.yaw + (other.yaw - self.yaw) * t,
            pitch: self.pitch + (other.pitch - self.pitch) * t,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Flight {
    from: OrbitPose,
    to: OrbitPose,
    elapsed: f32,
    duration: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitController {
    pub pose: OrbitPose,
    pub min_distance: f32,
    pub max_distance: f32,
    pub damping: f32,
    pub auto_rotate: f32,
    angular_velocity: Vec2,
    zoom_velocity: f32,
    flight: Option<Flight>,
}

impl OrbitController {
    pub fn new(pose: OrbitPose) -> Self {
        Self {
            pose,
            min_distance: 0.1,
            max_distance: 1.0e7,
            damping: 6.0,
            auto_rotate: 0.0,
            angular_velocity: Vec2::ZERO,
            zoom_velocity: 0.0,
            flight: None,
        }
    }

    pub fn fly_to(&mut self, to: OrbitPose, duration: f32) {
        let mut to = to;
        let turn = std::f32::consts::TAU;
        to.yaw =
            self.pose.yaw + (to.yaw - self.pose.yaw + turn * 0.5).rem_euclid(turn) - turn * 0.5;
        self.flight = Some(Flight {
            from: self.pose,
            to,
            elapsed: 0.0,
            duration: duration.max(1.0e-3),
        });
        self.angular_velocity = Vec2::ZERO;
        self.zoom_velocity = 0.0;
    }

    pub fn is_flying(&self) -> bool {
        self.flight.is_some()
    }

    pub fn update(&mut self, input: &InputState, dt: f32) {
        let drag = input.drag_delta();
        let wheel = input.wheel_delta();
        let pinch = input.pinch_ratio();
        let interacting = drag != Vec2::ZERO || wheel != 0.0 || (pinch - 1.0).abs() > 1.0e-4;
        if interacting {
            self.flight = None;
        }
        if let Some(flight) = &mut self.flight {
            flight.elapsed += dt;
            let t = (flight.elapsed / flight.duration).min(1.0);
            self.pose = flight.from.lerp(&flight.to, ease_in_out(t));
            if t >= 1.0 {
                self.flight = None;
            }
            return;
        }
        let decay = (-self.damping * dt).exp();
        if drag != Vec2::ZERO && dt > 0.0 {
            let step = drag * ROTATE_RADIANS_PER_PIXEL;
            self.angular_velocity = step / dt;
        } else {
            self.angular_velocity *= decay;
        }
        let zoom_impulse = wheel * ZOOM_PER_WHEEL_PIXEL - pinch.max(1.0e-3).ln();
        if zoom_impulse != 0.0 && dt > 0.0 {
            self.zoom_velocity = zoom_impulse / dt;
        } else {
            self.zoom_velocity *= decay;
        }
        self.pose.yaw -= self.angular_velocity.x * dt + self.auto_rotate * dt;
        self.pose.pitch =
            (self.pose.pitch + self.angular_velocity.y * dt).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        self.pose.distance = (self.pose.distance * (self.zoom_velocity * dt).exp())
            .clamp(self.min_distance, self.max_distance);
    }

    pub fn apply(&self, camera: &mut Camera) {
        camera.position = self.pose.eye();
        camera.aim(self.pose.target, Vec3::Y);
    }
}

fn ease_in_out(t: f32) -> f32 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::PointerKind;

    fn pose() -> OrbitPose {
        OrbitPose {
            target: Vec3::ZERO,
            distance: 10.0,
            yaw: 0.0,
            pitch: 0.3,
        }
    }

    #[test]
    fn drag_rotates_and_inertia_decays() {
        let mut orbit = OrbitController::new(pose());
        let mut input = InputState::default();
        input.pointer_down(1, PointerKind::Mouse, Vec2::ZERO, 1);
        input.pointer_move(1, Vec2::new(50.0, 0.0), 1);
        orbit.update(&input, 1.0 / 60.0);
        let after_drag = orbit.pose.yaw;
        assert!(after_drag < 0.0);
        input.end_frame();
        input.pointer_up(1);
        orbit.update(&input, 1.0 / 60.0);
        let coasting = orbit.pose.yaw;
        assert!(coasting < after_drag);
        for _ in 0..600 {
            orbit.update(&input, 1.0 / 60.0);
        }
        let settled = orbit.pose.yaw;
        orbit.update(&input, 1.0 / 60.0);
        assert!((orbit.pose.yaw - settled).abs() < 1.0e-6);
    }

    #[test]
    fn wheel_zooms_out_and_pinch_zooms_in() {
        let mut orbit = OrbitController::new(pose());
        let mut input = InputState::default();
        input.wheel(100.0);
        orbit.update(&input, 1.0 / 60.0);
        assert!(orbit.pose.distance > 10.0);
        let mut orbit = OrbitController::new(pose());
        let mut input = InputState::default();
        input.pinch_by(2.0);
        orbit.update(&input, 1.0 / 60.0);
        assert!(orbit.pose.distance < 10.0);
    }

    #[test]
    fn fly_to_arrives_exactly() {
        let mut orbit = OrbitController::new(pose());
        let goal = OrbitPose {
            target: Vec3::new(5.0, 0.0, 0.0),
            distance: 2.0,
            yaw: 1.0,
            pitch: -0.2,
        };
        orbit.fly_to(goal, 1.0);
        let input = InputState::default();
        for _ in 0..70 {
            orbit.update(&input, 1.0 / 60.0);
        }
        assert!(!orbit.is_flying());
        assert!(orbit.pose.target.distance(goal.target) < 1.0e-4);
        assert!((orbit.pose.distance - 2.0).abs() < 1.0e-4);
        assert!((orbit.pose.yaw - 1.0).abs() < 1.0e-4);
    }
}
