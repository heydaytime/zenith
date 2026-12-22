use glam::{DVec2, Vec2};
use zenith_core::input::InputState;

pub const MIN_ZOOM: f64 = -0.5;
const MAGNIFY_STEPS: f64 = 2.0;
const WHEEL_ZOOM: f64 = 0.0025;
const ZOOM_RATE: f64 = 12.0;
const GLIDE_DECAY: f64 = 4.0;
const VELOCITY_SMOOTHING: f64 = 0.35;

pub fn uv_from_lon_lat(lon: f64, lat: f64) -> DVec2 {
    DVec2::new((lon + 180.0) / 360.0, (90.0 - lat) / 180.0)
}

pub fn lon_lat_from_uv(uv: DVec2) -> DVec2 {
    DVec2::new(uv.x * 360.0 - 180.0, 90.0 - uv.y * 180.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fly {
    from: DVec2,
    to: DVec2,
    from_zoom: f64,
    to_zoom: f64,
    arc: f64,
    seconds: f64,
    elapsed: f64,
}

impl Fly {
    fn at(&self, t: f64) -> (DVec2, f64) {
        let s = t * t * (3.0 - 2.0 * t);
        let center = self.from + (self.to - self.from) * s;
        let zoom =
            self.from_zoom + (self.to_zoom - self.from_zoom) * s - self.arc * 4.0 * s * (1.0 - s);
        (center, zoom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapCamera {
    center: DVec2,
    zoom: f64,
    zoom_target: f64,
    velocity: DVec2,
    max_zoom: f64,
    fly: Option<Fly>,
}

impl MapCamera {
    pub fn new(finest_width: f64) -> Self {
        Self {
            center: DVec2::splat(0.5),
            zoom: 0.0,
            zoom_target: 0.0,
            velocity: DVec2::ZERO,
            max_zoom: finest_width.log2(),
            fly: None,
        }
    }

    pub fn center(&self) -> DVec2 {
        self.center
    }

    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    pub fn flying(&self) -> bool {
        self.fly.is_some()
    }

    fn zoom_limit(&self, width: f64) -> f64 {
        self.max_zoom - width.max(1.0).log2() + MAGNIFY_STEPS
    }

    pub fn world_pixels(&self, width: f64) -> f64 {
        width.max(1.0) * self.zoom.exp2()
    }

    pub fn pixel_uv(&self, width: f64) -> DVec2 {
        let world = self.world_pixels(width);
        DVec2::new(1.0 / world, 2.0 / world)
    }

    pub fn set_view(&mut self, center: DVec2, zoom: f64) {
        self.center = wrap(center);
        self.zoom = zoom.max(MIN_ZOOM);
        self.zoom_target = self.zoom;
        self.velocity = DVec2::ZERO;
        self.fly = None;
    }

    pub fn fly_to(&mut self, center: DVec2, zoom: f64, seconds: f64) {
        let from = self.center;
        let mut to = wrap(center);
        to.x = from.x + (to.x - from.x + 0.5).rem_euclid(1.0) - 0.5;
        let distance = (to - from).length();
        let low = self.zoom.min(zoom);
        let arc = ((1.0_f64 + distance * low.exp2() * 2.0).log2() - 1.0).clamp(0.0, low - MIN_ZOOM);
        self.fly = Some(Fly {
            from,
            to,
            from_zoom: self.zoom,
            to_zoom: zoom.max(MIN_ZOOM),
            arc,
            seconds: seconds.max(1e-3),
            elapsed: 0.0,
        });
        self.velocity = DVec2::ZERO;
    }

    pub fn update(&mut self, input: &InputState, dt: f64, extent: Vec2) {
        let width = f64::from(extent.x);
        let limit = self.zoom_limit(width);
        let drag = input.drag_delta().as_dvec2();
        let wheel = f64::from(input.wheel_delta());
        let pinch = f64::from(input.pinch_ratio());
        let touched = drag != DVec2::ZERO || wheel != 0.0 || (pinch - 1.0).abs() > 1e-6;
        if let Some(fly) = self.fly.as_mut() {
            if touched {
                self.zoom_target = self.zoom;
                self.fly = None;
            } else {
                fly.elapsed += dt;
                let t = (fly.elapsed / fly.seconds).min(1.0);
                let (center, zoom) = fly.at(t);
                self.center = wrap(center);
                self.zoom = zoom.clamp(MIN_ZOOM, limit);
                self.zoom_target = self.zoom;
                if t >= 1.0 {
                    self.fly = None;
                }
                return;
            }
        }
        let pixel = self.pixel_uv(width);
        if drag == DVec2::ZERO {
            self.center += self.velocity * dt;
            self.velocity *= (-GLIDE_DECAY * dt).exp();
        } else {
            let moved = -drag * pixel;
            self.center += moved;
            if dt > 0.0 {
                self.velocity = self.velocity.lerp(moved / dt, VELOCITY_SMOOTHING);
            }
        }
        if pinch > 0.0 {
            self.zoom_target += pinch.log2();
        }
        self.zoom_target = (self.zoom_target - wheel * WHEEL_ZOOM).clamp(MIN_ZOOM, limit);
        self.zoom += (self.zoom_target - self.zoom) * (1.0 - (-ZOOM_RATE * dt).exp());
        self.center = wrap(self.center);
    }
}

fn wrap(uv: DVec2) -> DVec2 {
    DVec2::new(uv.x.rem_euclid(1.0), uv.y.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_core::input::PointerKind;

    #[test]
    fn longitude_and_latitude_map_to_equirectangular_uv() {
        let uv = uv_from_lon_lat(-90.0, 45.0);
        assert_eq!(uv, DVec2::new(0.25, 0.25));
        assert_eq!(lon_lat_from_uv(uv), DVec2::new(-90.0, 45.0));
    }

    #[test]
    fn a_released_drag_glides_and_slows() {
        let mut camera = MapCamera::new(86400.0);
        let extent = Vec2::new(1000.0, 500.0);
        let mut input = InputState::default();
        input.pointer_down(1, PointerKind::Mouse, Vec2::new(500.0, 250.0), 1);
        input.pointer_move(1, Vec2::new(490.0, 250.0), 1);
        camera.update(&input, 1.0 / 60.0, extent);
        input.end_frame();
        input.pointer_up(1);
        let after_drag = camera.center().x;
        assert!((after_drag - 0.51).abs() < 1e-9);
        camera.update(&input, 1.0 / 60.0, extent);
        let first = camera.center().x - after_drag;
        camera.update(&input, 1.0 / 60.0, extent);
        let second = camera.center().x - after_drag - first;
        assert!(first > 0.0 && second > 0.0 && second < first);
    }

    #[test]
    fn flights_end_exactly_at_the_target_and_wrap_the_short_way() {
        let mut camera = MapCamera::new(86400.0);
        camera.set_view(DVec2::new(0.95, 0.5), 3.0);
        camera.fly_to(DVec2::new(0.05, 0.4), 5.0, 1.0);
        let input = InputState::default();
        let mut farthest: f64 = 0.0;
        for _ in 0..70 {
            camera.update(&input, 1.0 / 60.0, Vec2::new(1000.0, 500.0));
            let gap = (camera.center().x - 0.95).rem_euclid(1.0);
            farthest = farthest.max(gap.min(1.0 - gap));
        }
        assert!(!camera.flying());
        assert!((camera.center() - DVec2::new(0.05, 0.4)).length() < 1e-9);
        assert!((camera.zoom() - 5.0).abs() < 1e-9);
        assert!(farthest <= 0.1 + 1e-9);
    }
}
