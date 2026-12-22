use std::f64::consts::FRAC_PI_2;

use glam::{DQuat, DVec2, DVec3, UVec2};
use zenith_core::input::{InputState, Key, PointerKind};

use crate::geo::{direction, east, latitude_longitude, north, sphere_entry, wrap_angle};

pub const GROUND_RADIUS_KM: f64 = 6360.0;
pub const MIN_ALTITUDE_KM: f64 = 350.0;
pub const MAX_ALTITUDE_KM: f64 = 60_000.0;
const MAX_PITCH: f64 = 89.0 * std::f64::consts::PI / 180.0;
const AUTO_PITCH: f64 = 70.0 * std::f64::consts::PI / 180.0;
const AUTO_PITCH_START_KM: f64 = 5000.0;
const AUTO_PITCH_FULL_KM: f64 = 150.0;
const SPIN_DAMPING: f64 = 3.5;
const ZOOM_DAMPING: f64 = 9.0;
const ZOOM_PER_WHEEL_PIXEL: f64 = 0.0016;
const ZOOM_GLIDE: f64 = 0.35;
const KEY_ZOOM_RATE: f64 = 1.6;
const KEY_TURN_RATE: f64 = 1.2;
const KEY_TILT_RATE: f64 = 0.8;
const DRIFT_RATE: f64 = 0.03;
const DRIFT_DELAY: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlobePose {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: f64,
    pub heading: f64,
    pub tilt: f64,
    pub roll: f64,
}

impl GlobePose {
    pub fn nadir(&self) -> DVec3 {
        direction(self.latitude, self.longitude)
    }

    pub fn pitch(&self) -> f64 {
        (auto_pitch(self.altitude) + self.tilt).clamp(0.0, MAX_PITCH)
    }

    #[must_use]
    pub fn with_pitch(mut self, pitch: f64) -> Self {
        self.tilt = pitch - auto_pitch(self.altitude);
        self
    }

    fn heading_direction(&self) -> DVec3 {
        let nadir = self.nadir();
        let (sin, cos) = self.heading.sin_cos();
        north(nadir) * cos + east(nadir) * sin
    }

    fn rotated(&self, rotation: DQuat) -> Self {
        let nadir = rotation * self.nadir();
        let heading = rotation * self.heading_direction();
        let (latitude, longitude) = latitude_longitude(nadir);
        Self {
            latitude,
            longitude,
            heading: heading.dot(east(nadir)).atan2(heading.dot(north(nadir))),
            ..*self
        }
    }
}

pub fn auto_pitch(altitude: f64) -> f64 {
    let span = (AUTO_PITCH_START_KM.ln() - altitude.max(1.0).ln())
        / (AUTO_PITCH_START_KM.ln() - AUTO_PITCH_FULL_KM.ln());
    let s = span.clamp(0.0, 1.0);
    AUTO_PITCH * s * s * (3.0 - 2.0 * s)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraFrame {
    pub eye: DVec3,
    pub right: DVec3,
    pub up: DVec3,
    pub forward: DVec3,
    pub tan_half: DVec2,
    pub center: DVec2,
}

pub fn ndc(pixel: DVec2, extent: UVec2) -> DVec2 {
    let size = extent.max(UVec2::ONE).as_dvec2();
    DVec2::new(pixel.x / size.x * 2.0 - 1.0, 1.0 - pixel.y / size.y * 2.0)
}

impl CameraFrame {
    pub fn centered(eye: DVec3, basis: [DVec3; 3], fov_y: f64, extent: UVec2) -> Self {
        let size = extent.max(UVec2::ONE).as_dvec2();
        let tan_half_y = (fov_y * 0.5).tan();
        let [right, up, forward] = basis;
        Self {
            eye,
            right,
            up,
            forward,
            tan_half: DVec2::new(tan_half_y * size.x / size.y, tan_half_y),
            center: DVec2::ZERO,
        }
    }

    pub fn scaled_right(&self) -> DVec3 {
        self.right * self.tan_half.x
    }

    pub fn scaled_up(&self) -> DVec3 {
        self.up * self.tan_half.y
    }

    pub fn axis(&self) -> DVec3 {
        self.forward - self.scaled_right() * self.center.x - self.scaled_up() * self.center.y
    }

    pub fn through(&self, ndc: DVec2) -> DVec3 {
        self.axis() + self.scaled_right() * ndc.x + self.scaled_up() * ndc.y
    }

    pub fn ray(&self, pixel: DVec2, extent: UVec2) -> DVec3 {
        self.through(ndc(pixel, extent)).normalize()
    }

    pub fn project(&self, direction: DVec3) -> Option<DVec2> {
        let depth = direction.dot(self.forward);
        (depth > 0.0).then(|| {
            DVec2::new(
                direction.dot(self.right) / depth / self.tan_half.x,
                direction.dot(self.up) / depth / self.tan_half.y,
            ) + self.center
        })
    }

    pub fn globe_point(&self, pixel: DVec2, extent: UVec2) -> Option<DVec3> {
        let direction = self.ray(pixel, extent);
        sphere_entry(self.eye, direction, GROUND_RADIUS_KM)
            .map(|distance| (self.eye + direction * distance).normalize())
    }

    fn grab_point(&self, pixel: DVec2, extent: UVec2) -> DVec3 {
        let direction = self.ray(pixel, extent);
        sphere_entry(self.eye, direction, GROUND_RADIUS_KM).map_or_else(
            || (self.eye + direction * (-self.eye.dot(direction)).max(0.0)).normalize(),
            |distance| (self.eye + direction * distance).normalize(),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Flight {
    from: GlobePose,
    to: GlobePose,
    peak: f64,
    elapsed: f64,
    duration: f64,
}

impl Flight {
    fn pose(&self, t: f64) -> GlobePose {
        let eased = ease_in_out(t);
        let from_nadir = self.from.nadir();
        let to_nadir = self.to.nadir();
        let nadir = slerp(from_nadir, to_nadir, eased);
        let (latitude, longitude) = latitude_longitude(nadir);
        let low = self.from.altitude.ln();
        let high = self.to.altitude.ln();
        let arc = 4.0 * eased * (1.0 - eased) * (self.peak.ln() - low.max(high)).max(0.0);
        let altitude = (low + (high - low) * eased + arc).exp();
        GlobePose {
            latitude,
            longitude,
            altitude,
            heading: self.from.heading + wrap_angle(self.to.heading - self.from.heading) * eased,
            tilt: self.from.tilt + (self.to.tilt - self.from.tilt) * eased,
            roll: self.from.roll + (self.to.roll - self.from.roll) * eased,
        }
    }
}

fn slerp(from: DVec3, to: DVec3, t: f64) -> DVec3 {
    let angle = from.angle_between(to);
    if angle < 1e-9 {
        return to;
    }
    let axis = from.cross(to);
    let axis = if axis.length_squared() > 1e-18 {
        axis.normalize()
    } else {
        from.any_orthonormal_vector()
    };
    DQuat::from_axis_angle(axis, angle * t) * from
}

fn ease_in_out(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlobeCamera {
    pub pose: GlobePose,
    pub fov_y: f64,
    pub drift: bool,
    spin: DVec3,
    zoom_velocity: f64,
    flight: Option<Flight>,
    idle: f64,
    pointer: Option<DVec2>,
}

impl GlobeCamera {
    pub fn new(pose: GlobePose, fov_y: f64) -> Self {
        Self {
            pose: clamp_pose(pose),
            fov_y,
            drift: true,
            spin: DVec3::ZERO,
            zoom_velocity: 0.0,
            flight: None,
            idle: 0.0,
            pointer: None,
        }
    }

    pub fn jump(&mut self, pose: GlobePose) {
        self.pose = clamp_pose(pose);
        self.flight = None;
        self.spin = DVec3::ZERO;
        self.zoom_velocity = 0.0;
        self.idle = 0.0;
    }

    pub fn fly_to(&mut self, pose: GlobePose, seconds: f64) {
        let to = clamp_pose(pose);
        let distance = self.pose.nadir().angle_between(to.nadir()) * GROUND_RADIUS_KM;
        self.flight = Some(Flight {
            from: self.pose,
            to,
            peak: (distance * 0.9)
                .max(self.pose.altitude)
                .max(to.altitude)
                .min(MAX_ALTITUDE_KM * 0.5),
            elapsed: 0.0,
            duration: seconds.max(1e-3),
        });
        self.spin = DVec3::ZERO;
        self.zoom_velocity = 0.0;
        self.idle = 0.0;
    }

    pub fn is_flying(&self) -> bool {
        self.flight.is_some()
    }

    pub fn destination(&self) -> Option<(Self, f64)> {
        self.flight.map(|flight| {
            let mut arrived = *self;
            arrived.pose = flight.to;
            arrived.flight = None;
            (arrived, flight.elapsed / flight.duration)
        })
    }

    pub fn pointer(&self) -> Option<DVec2> {
        self.pointer
    }

    pub fn frame(&self, extent: UVec2) -> CameraFrame {
        let pose = &self.pose;
        let nadir = pose.nadir();
        let heading = pose.heading_direction();
        let (sin_pitch, cos_pitch) = pose.pitch().sin_cos();
        let forward = -nadir * cos_pitch + heading * sin_pitch;
        let up = nadir * sin_pitch + heading * cos_pitch;
        let right = forward.cross(up);
        let roll = DQuat::from_axis_angle(forward, -pose.roll);
        CameraFrame::centered(
            nadir * (GROUND_RADIUS_KM + pose.altitude),
            [roll * right, roll * up, forward],
            self.fov_y,
            extent,
        )
    }

    pub fn update(&mut self, input: &InputState, dt: f64, extent: UVec2) {
        let mut active = input.active_pointers();
        let primary = active.next().copied();
        let single = primary.filter(|_| active.next().is_none());
        if let Some(pointer) = primary {
            self.pointer = Some(pointer.position.as_dvec2());
        }
        let wheel = f64::from(input.wheel_delta());
        let pinch = f64::from(input.pinch_ratio()).max(1e-3);
        let keys = key_axes(input);
        let held = single
            .is_some_and(|pointer| pointer.buttons != 0 || pointer.kind == PointerKind::Touch);
        let interacting = held
            || input.active_count() >= 2
            || wheel != 0.0
            || (pinch - 1.0).abs() > 1e-4
            || keys != KeyAxes::default();
        if interacting {
            self.flight = None;
            self.idle = 0.0;
        } else {
            self.idle += dt;
        }
        if let Some(flight) = &mut self.flight {
            flight.elapsed += dt;
            let t = flight.elapsed / flight.duration;
            self.pose = flight.pose(t.min(1.0));
            if t >= 1.0 {
                self.flight = None;
            }
            return;
        }
        let frame = self.frame(extent);
        self.update_spin(input, dt, extent, &frame, held);
        let zoom_impulse =
            wheel * ZOOM_PER_WHEEL_PIXEL - pinch.ln() + keys.zoom * KEY_ZOOM_RATE * dt;
        self.update_zoom(zoom_impulse, dt, extent, &frame);
        self.apply_keys(keys, dt);
        if self.drift && self.idle > DRIFT_DELAY {
            let ramp = ((self.idle - DRIFT_DELAY) / 3.0).clamp(0.0, 1.0);
            let rate = DRIFT_RATE * (self.pose.altitude / 20_000.0).min(1.0).powf(0.7) * ramp;
            self.pose = self.pose.rotated(DQuat::from_rotation_y(-rate * dt));
        }
        self.pose = clamp_pose(self.pose);
    }

    fn update_spin(
        &mut self,
        input: &InputState,
        dt: f64,
        extent: UVec2,
        frame: &CameraFrame,
        held: bool,
    ) {
        let drag = input.drag_delta().as_dvec2();
        if held && let Some(now) = self.pointer {
            if drag == DVec2::ZERO || dt <= 0.0 {
                self.spin = DVec3::ZERO;
                return;
            }
            let grabbed = frame.grab_point(now - drag, extent);
            let current = frame.grab_point(now, extent);
            let rotation = DQuat::from_rotation_arc(current, grabbed);
            self.pose = self.pose.rotated(rotation);
            self.spin = rotation.to_scaled_axis() / dt;
            return;
        }
        if self.spin.length_squared() > 1e-12 {
            self.pose = self.pose.rotated(DQuat::from_scaled_axis(self.spin * dt));
            self.spin *= (-SPIN_DAMPING * dt).exp();
        }
    }

    fn update_zoom(&mut self, impulse: f64, dt: f64, extent: UVec2, frame: &CameraFrame) {
        let step = if impulse == 0.0 {
            self.zoom_velocity *= (-ZOOM_DAMPING * dt).exp();
            self.zoom_velocity * dt
        } else {
            if dt > 0.0 {
                self.zoom_velocity = impulse / dt * ZOOM_GLIDE;
            }
            impulse
        };
        if step == 0.0 {
            return;
        }
        let before = self.pose.altitude;
        self.pose.altitude = (before * step.exp()).clamp(MIN_ALTITUDE_KM, MAX_ALTITUDE_KM);
        let shrink = 1.0 - self.pose.altitude / before;
        if shrink > 0.0
            && let Some(pixel) = self.pointer
            && let Some(target) = frame.globe_point(pixel, extent)
            && let Some(center) = frame.globe_point(extent.as_dvec2() * 0.5, extent)
        {
            let toward = DQuat::from_rotation_arc(center, target);
            let rotation = DQuat::IDENTITY.slerp(toward, shrink);
            self.pose = self.pose.rotated(rotation);
        }
    }

    fn apply_keys(&mut self, keys: KeyAxes, dt: f64) {
        if keys.pan != DVec2::ZERO {
            let rate = 0.9 * (self.pose.altitude / GROUND_RADIUS_KM).min(1.0) * dt;
            let nadir = self.pose.nadir();
            let heading = self.pose.heading_direction();
            let side = heading.cross(nadir);
            let rotation = DQuat::from_axis_angle(nadir.cross(heading), keys.pan.y * rate)
                * DQuat::from_axis_angle(nadir.cross(side), keys.pan.x * rate);
            self.pose = self.pose.rotated(rotation);
        }
        self.pose.heading = wrap_angle(self.pose.heading + keys.turn * KEY_TURN_RATE * dt);
        self.pose.tilt += keys.tilt * KEY_TILT_RATE * dt;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct KeyAxes {
    pan: DVec2,
    zoom: f64,
    turn: f64,
    tilt: f64,
}

fn axis(input: &InputState, negative: Key, positive: Key) -> f64 {
    f64::from(u8::from(input.is_down(positive))) - f64::from(u8::from(input.is_down(negative)))
}

fn key_axes(input: &InputState) -> KeyAxes {
    let shift = input.is_down(Key::Shift);
    let vertical = axis(input, Key::ArrowDown, Key::ArrowUp);
    KeyAxes {
        pan: DVec2::new(
            axis(input, Key::ArrowLeft, Key::ArrowRight),
            if shift { 0.0 } else { vertical },
        ),
        zoom: axis(input, Key::Plus, Key::Minus),
        turn: axis(input, Key::Q, Key::E),
        tilt: if shift { vertical } else { 0.0 },
    }
}

fn clamp_pose(pose: GlobePose) -> GlobePose {
    let altitude = pose.altitude.clamp(MIN_ALTITUDE_KM, MAX_ALTITUDE_KM);
    let auto = auto_pitch(altitude);
    GlobePose {
        latitude: pose.latitude.clamp(-FRAC_PI_2, FRAC_PI_2),
        longitude: wrap_angle(pose.longitude),
        altitude,
        heading: wrap_angle(pose.heading),
        tilt: pose.tilt.clamp(-auto, MAX_PITCH - auto),
        roll: pose.roll,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_core::input::PointerKind;

    fn pose(altitude: f64) -> GlobePose {
        GlobePose {
            latitude: 0.3,
            longitude: -0.5,
            altitude,
            heading: 0.0,
            tilt: 0.0,
            roll: 0.0,
        }
    }

    #[test]
    fn high_orbit_looks_straight_down_and_low_orbit_tilts_toward_the_horizon() {
        let high = GlobeCamera::new(pose(20_000.0), 0.7);
        let frame = high.frame(UVec2::new(640, 360));
        assert!((frame.forward + high.pose.nadir()).length() < 1e-9);
        let low = GlobeCamera::new(pose(200.0), 0.7);
        assert!(low.pose.pitch() > 1.0);
        let center = low
            .frame(UVec2::new(640, 360))
            .globe_point(DVec2::new(320.0, 180.0), UVec2::new(640, 360));
        assert!(center.is_some());
    }

    #[test]
    fn the_point_under_the_cursor_follows_a_drag() {
        let extent = UVec2::new(800, 600);
        let mut camera = GlobeCamera::new(pose(8000.0), 0.8);
        camera.drift = false;
        let start = DVec2::new(420.0, 330.0);
        let end = DVec2::new(520.0, 280.0);
        let grabbed = camera.frame(extent).globe_point(start, extent);
        let mut input = InputState::default();
        input.pointer_down(1, PointerKind::Mouse, start.as_vec2(), 1);
        input.pointer_move(1, end.as_vec2(), 1);
        camera.update(&input, 1.0 / 60.0, extent);
        let landed = camera.frame(extent).globe_point(end, extent);
        assert!(
            grabbed
                .zip(landed)
                .is_some_and(|(grabbed, landed)| grabbed.angle_between(landed) < 1e-6)
        );
    }

    #[test]
    fn released_spin_coasts_then_settles() {
        let extent = UVec2::new(800, 600);
        let mut camera = GlobeCamera::new(pose(8000.0), 0.8);
        camera.drift = false;
        let mut input = InputState::default();
        input.pointer_down(1, PointerKind::Mouse, [400.0, 300.0].into(), 1);
        input.pointer_move(1, [430.0, 300.0].into(), 1);
        camera.update(&input, 1.0 / 60.0, extent);
        input.end_frame();
        input.pointer_up(1);
        let released = camera.pose.longitude;
        camera.update(&input, 1.0 / 60.0, extent);
        assert!((camera.pose.longitude - released).abs() > 1e-5);
        for _ in 0..900 {
            camera.update(&input, 1.0 / 60.0, extent);
        }
        let settled = camera.pose.longitude;
        camera.update(&input, 1.0 / 60.0, extent);
        assert!((camera.pose.longitude - settled).abs() < 1e-9);
    }

    #[test]
    fn wheel_zoom_is_clamped_to_the_altitude_range() {
        let extent = UVec2::new(800, 600);
        let mut camera = GlobeCamera::new(pose(300.0), 0.8);
        let mut input = InputState::default();
        for _ in 0..200 {
            input.wheel(-400.0);
            camera.update(&input, 1.0 / 60.0, extent);
            input.end_frame();
        }
        assert!((camera.pose.altitude - MIN_ALTITUDE_KM).abs() < 1e-9);
        for _ in 0..400 {
            input.wheel(400.0);
            camera.update(&input, 1.0 / 60.0, extent);
            input.end_frame();
        }
        assert!((camera.pose.altitude - MAX_ALTITUDE_KM).abs() < 1e-9);
    }

    #[test]
    fn flight_follows_a_great_circle_and_arrives() {
        let mut camera = GlobeCamera::new(pose(1000.0), 0.8);
        let goal = GlobePose {
            latitude: 0.9,
            longitude: 2.0,
            altitude: 400.0,
            heading: 1.0,
            tilt: 0.0,
            roll: 0.0,
        };
        camera.fly_to(goal, 2.0);
        let input = InputState::default();
        let mut peak: f64 = 0.0;
        for _ in 0..130 {
            camera.update(&input, 1.0 / 60.0, UVec2::new(640, 360));
            peak = peak.max(camera.pose.altitude);
        }
        assert!(!camera.is_flying());
        assert!(peak > 2000.0);
        assert!(camera.pose.nadir().angle_between(goal.nadir()) < 1e-9);
        assert!((camera.pose.altitude - 400.0).abs() < 1e-6);
        assert!((camera.pose.heading - 1.0).abs() < 1e-9);
    }
}
