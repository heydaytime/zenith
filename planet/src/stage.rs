use glam::{DMat3, DVec2, DVec3};

use crate::camera::{CameraFrame, GROUND_RADIUS_KM};

pub const STAGE_FOV_Y_DEGREES: f64 = 30.0;
pub const MIN_STAGE_DISTANCE: f64 = 1.05;
pub const MAX_STAGE_DISTANCE: f64 = 100.0;
pub const DEFAULT_SUN_VIEW: DVec3 = DVec3::new(-0.62, 0.34, 0.71);

const SITE_FROM_PLANET: DMat3 = DMat3::from_cols(
    DVec3::new(0.0, 0.0, -1.0),
    DVec3::new(0.0, 1.0, 0.0),
    DVec3::new(1.0, 0.0, 0.0),
);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StagePose {
    pub turn: f64,
    pub tilt: f64,
    pub distance: f64,
    pub center: DVec2,
    pub side: f64,
    pub size: DVec2,
}

impl StagePose {
    pub fn planet_from_view(&self) -> DMat3 {
        let globe = DMat3::from_rotation_x(self.tilt) * DMat3::from_rotation_y(self.turn);
        (globe * SITE_FROM_PLANET).transpose()
    }

    pub fn frame(&self) -> CameraFrame {
        let planet = self.planet_from_view();
        let tan = (STAGE_FOV_Y_DEGREES.to_radians() * 0.5).tan();
        CameraFrame {
            eye: planet * DVec3::new(0.0, 0.0, self.distance * GROUND_RADIUS_KM),
            right: planet * DVec3::X,
            up: planet * DVec3::Y,
            forward: planet * DVec3::NEG_Z,
            tan_half: self.size * (tan / self.side),
            center: DVec2::new(
                2.0 * self.center.x / self.size.x - 1.0,
                1.0 - 2.0 * self.center.y / self.size.y,
            ),
        }
    }

    pub fn sun(&self, sun_view: DVec3) -> DVec3 {
        (self.planet_from_view() * sun_view).normalize()
    }
}

#[cfg(test)]
mod tests {
    use glam::{UVec2, Vec2};
    use zenith_core::camera::{Camera, Lens};

    use super::*;
    use crate::geo::{latitude_longitude, sphere_entry};

    fn site_surface(longitude: f64, latitude: f64) -> DVec3 {
        let phi = (longitude + 180.0).to_radians();
        let theta = (90.0 - latitude).to_radians();
        DVec3::new(
            -phi.cos() * theta.sin(),
            theta.cos(),
            phi.sin() * theta.sin(),
        )
    }

    fn site_globe(pose: &StagePose) -> DMat3 {
        DMat3::from_rotation_x(pose.tilt) * DMat3::from_rotation_y(pose.turn)
    }

    fn site_pixel(pose: &StagePose, longitude: f64, latitude: f64) -> Option<DVec2> {
        let point = site_globe(pose) * site_surface(longitude, latitude);
        let camera = DVec3::new(0.0, 0.0, pose.distance);
        if point.dot(camera - point) <= 0.0 {
            return None;
        }
        let toward = point - camera;
        let tan = 15.0_f64.to_radians().tan();
        let x = toward.x / -toward.z / tan;
        let y = toward.y / -toward.z / tan;
        Some(DVec2::new(
            pose.center.x + x * pose.side * 0.5,
            pose.center.y - y * pose.side * 0.5,
        ))
    }

    fn ground(frame: &CameraFrame, direction: DVec3) -> Option<(f64, f64)> {
        sphere_entry(frame.eye, direction, GROUND_RADIUS_KM)
            .map(|distance| latitude_longitude(frame.eye + direction * distance))
    }

    fn angle_between(a: (f64, f64), latitude: f64, longitude: f64) -> f64 {
        let expected = crate::geo::direction(latitude.to_radians(), longitude.to_radians());
        crate::geo::direction(a.0, a.1).angle_between(expected)
    }

    fn core_camera(frame: &CameraFrame) -> Camera {
        let basis = glam::Mat3::from_cols(
            frame.right.as_vec3(),
            frame.up.as_vec3(),
            -frame.forward.as_vec3(),
        );
        Camera {
            position: glam::Vec3::ZERO,
            rotation: glam::Quat::from_mat3(&basis).normalize(),
            fov_y: (2.0 * frame.tan_half.y.atan()) as f32,
            near: 1.0,
            jitter_px: Vec2::ZERO,
            lens: Lens::Shifted {
                aspect: (frame.tan_half.x / frame.tan_half.y) as f32,
                center: frame.center.as_vec2(),
            },
        }
    }

    fn poses() -> Vec<StagePose> {
        let mut poses = Vec::new();
        for (turn, tilt) in [(0.0, 0.0), (1.1, 0.35), (-2.4, -0.6), (3.0, 1.2)] {
            for zoom in [1.0, 3.0, 24.0] {
                for (size, center) in [
                    (DVec2::new(700.0, 700.0), DVec2::new(350.0, 350.0)),
                    (DVec2::new(1440.0, 900.0), DVec2::new(980.0, 410.0)),
                    (DVec2::new(390.0, 844.0), DVec2::new(160.0, 520.0)),
                ] {
                    for lift in [0.0, 0.6] {
                        poses.push(StagePose {
                            turn,
                            tilt,
                            distance: 4.7 * (1.0 + lift),
                            center,
                            side: 640.0 * zoom,
                            size,
                        });
                    }
                }
            }
        }
        poses
    }

    #[test]
    fn the_engine_ray_through_a_site_pixel_lands_on_its_place() {
        let mut checked = 0;
        for pose in poses() {
            let frame = pose.frame();
            let camera = core_camera(&frame);
            let extent = (pose.size * 2.0).as_uvec2();
            for latitude in (-80..=80).step_by(10) {
                for longitude in (-180..180).step_by(15) {
                    let (latitude, longitude) = (f64::from(latitude), f64::from(longitude));
                    let Some(pixel) = site_pixel(&pose, longitude, latitude) else {
                        continue;
                    };
                    if pixel.x < 0.0
                        || pixel.y < 0.0
                        || pixel.x > pose.size.x
                        || pixel.y > pose.size.y
                    {
                        continue;
                    }
                    let device = pixel * 2.0;
                    let direction = frame.ray(device, extent);
                    let Some(hit) = ground(&frame, direction) else {
                        continue;
                    };
                    assert!(
                        angle_between(hit, latitude, longitude) < 1e-4,
                        "{pose:?} at {latitude}, {longitude}"
                    );
                    let core = camera
                        .ray(device.as_vec2(), extent)
                        .direction
                        .as_dvec3()
                        .normalize();
                    assert!(
                        core.angle_between(direction) < 2e-6,
                        "core camera disagrees for {pose:?}"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 2000, "only {checked} places were on screen");
    }

    #[test]
    fn the_stage_projects_places_where_the_site_does() {
        for pose in poses() {
            let frame = pose.frame();
            let extent = UVec2::new(1000, 1000);
            for (longitude, latitude) in [(0.0, 0.0), (-74.0, 40.7), (139.7, 35.7), (18.4, -33.9)] {
                let Some(pixel) = site_pixel(&pose, longitude, latitude) else {
                    continue;
                };
                let place =
                    crate::geo::direction(f64::to_radians(latitude), f64::to_radians(longitude))
                        * GROUND_RADIUS_KM;
                let ndc = frame.project(place - frame.eye);
                let expected = crate::camera::ndc(pixel / pose.size * extent.as_dvec2(), extent);
                assert!(
                    ndc.is_some_and(|ndc| ndc.distance(expected) < 1e-9),
                    "{pose:?}"
                );
            }
        }
    }
}
