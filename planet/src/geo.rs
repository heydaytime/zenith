use std::f64::consts::{PI, TAU};

use glam::DVec3;

pub fn direction(latitude: f64, longitude: f64) -> DVec3 {
    let (sin_lat, cos_lat) = latitude.sin_cos();
    let (sin_lon, cos_lon) = longitude.sin_cos();
    DVec3::new(cos_lat * sin_lon, sin_lat, cos_lat * cos_lon)
}

pub fn latitude_longitude(direction: DVec3) -> (f64, f64) {
    let unit = direction.normalize();
    (unit.y.clamp(-1.0, 1.0).asin(), unit.x.atan2(unit.z))
}

pub fn wrap_angle(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}

pub fn east(normal: DVec3) -> DVec3 {
    let horizontal = DVec3::new(normal.z, 0.0, -normal.x);
    let length = horizontal.length();
    if length > 1e-9 {
        horizontal / length
    } else {
        DVec3::X
    }
}

pub fn north(normal: DVec3) -> DVec3 {
    normal.cross(east(normal))
}

pub fn sphere_entry(origin: DVec3, direction: DVec3, radius: f64) -> Option<f64> {
    let closest = -origin.dot(direction);
    let miss = (origin + direction * closest).length();
    if miss >= radius {
        return None;
    }
    let half = ((radius - miss) * (radius + miss)).sqrt();
    let near = closest - half;
    (near > 0.0).then_some(near)
}
