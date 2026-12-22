use glam::{DVec2, DVec3, UVec2};

use crate::camera::{CameraFrame, GROUND_RADIUS_KM};
use crate::geo::sphere_entry;

const GRID: (u32, u32) = (16, 9);
const DAY_LUMINANCE: f64 = 0.11;
const NIGHT_LUMINANCE: f64 = 0.004;
const KEY: f64 = 0.22;
const LIMB_LUMINANCE: f64 = 0.05;
const LIMB_REACH_KM: f64 = 60.0;
const SUN_IN_VIEW_LUMINANCE: f64 = 0.035;
const ADAPTATION_RATE: f64 = 2.0;
const MIN_EXPOSURE: f64 = 0.25;
const MAX_EXPOSURE: f64 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exposure {
    pub automatic: bool,
    pub compensation_ev: f64,
    adapted_log: Option<f64>,
}

impl Default for Exposure {
    fn default() -> Self {
        Self {
            automatic: true,
            compensation_ev: 0.0,
            adapted_log: None,
        }
    }
}

fn daylight(mu_sun: f64) -> f64 {
    let s = ((mu_sun + 0.08) / 0.38).clamp(0.0, 1.0);
    let lit = s * s * (3.0 - 2.0 * s);
    DAY_LUMINANCE * lit * (0.35 + 0.65 * mu_sun.clamp(0.0, 1.0))
}

pub fn metered_luminance(frame: &CameraFrame, sun: DVec3, extent: UVec2) -> f64 {
    let size = extent.max(UVec2::ONE).as_dvec2();
    let mut total = 0.0;
    let mut hits = 0.0;
    for row in 0..GRID.1 {
        for column in 0..GRID.0 {
            let cell = DVec2::new(
                (f64::from(column) + 0.5) / f64::from(GRID.0),
                (f64::from(row) + 0.5) / f64::from(GRID.1),
            );
            let direction = frame.ray(cell * size, extent);
            if let Some(distance) = sphere_entry(frame.eye, direction, GROUND_RADIUS_KM) {
                let normal = (frame.eye + direction * distance).normalize();
                total += daylight(normal.dot(sun)) + NIGHT_LUMINANCE;
                hits += 1.0;
            } else if let Some(glow) = limb_glow(frame.eye, direction, sun) {
                total += glow;
                hits += 1.0;
            }
        }
    }
    let planet = if hits == 0.0 {
        NIGHT_LUMINANCE
    } else {
        total / hits
    };
    if sun_in_view(frame, sun) {
        planet.max(SUN_IN_VIEW_LUMINANCE)
    } else {
        planet
    }
}

fn limb_glow(eye: DVec3, direction: DVec3, sun: DVec3) -> Option<f64> {
    let closest = -eye.dot(direction);
    let tangent = eye + direction * closest;
    let height = tangent.length() - GROUND_RADIUS_KM;
    if closest <= 0.0 || height > LIMB_REACH_KM {
        return None;
    }
    let s = ((tangent.normalize().dot(sun) + 0.15) / 0.3).clamp(0.0, 1.0);
    Some(LIMB_LUMINANCE * s * s * (3.0 - 2.0 * s) + NIGHT_LUMINANCE)
}

fn sun_in_view(frame: &CameraFrame, sun: DVec3) -> bool {
    if sphere_entry(frame.eye, sun, GROUND_RADIUS_KM).is_some() {
        return false;
    }
    frame
        .project(sun)
        .is_some_and(|ndc| ndc.x.abs() < 1.05 && ndc.y.abs() < 1.05)
}

impl Exposure {
    pub fn snap(&mut self) {
        self.adapted_log = None;
    }

    pub fn fixed(&mut self, exposure: f64) -> f32 {
        self.adapted_log = None;
        (exposure * self.compensation_ev.exp2()) as f32
    }

    pub fn update(&mut self, metered: f64, dt: f64) -> f32 {
        let compensation = self.compensation_ev.exp2();
        if !self.automatic {
            self.adapted_log = None;
            return compensation as f32;
        }
        let target = (KEY / metered).clamp(MIN_EXPOSURE, MAX_EXPOSURE).ln();
        let current = self.adapted_log.map_or(target, |current| {
            current + (target - current) * (1.0 - (-ADAPTATION_RATE * dt).exp())
        });
        self.adapted_log = Some(current);
        (current.exp() * compensation) as f32
    }

    pub fn value(&self) -> f64 {
        self.adapted_log.map_or(1.0, f64::exp) * self.compensation_ev.exp2()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_over(sun: DVec3) -> (CameraFrame, DVec3) {
        let eye = DVec3::Z * (GROUND_RADIUS_KM + 20_000.0);
        (
            CameraFrame::centered(
                eye,
                [DVec3::X, DVec3::Y, -DVec3::Z],
                2.0 * 0.35_f64.atan(),
                UVec2::new(640, 360),
            ),
            sun,
        )
    }

    #[test]
    fn night_side_meters_darker_and_raises_exposure() {
        let extent = UVec2::new(640, 360);
        let (day_frame, day_sun) = frame_over(DVec3::Z);
        let (night_frame, night_sun) = frame_over(-DVec3::Z);
        let day = metered_luminance(&day_frame, day_sun, extent);
        let night = metered_luminance(&night_frame, night_sun, extent);
        assert!(day > night * 10.0);
        let mut exposure = Exposure::default();
        let bright = exposure.update(day, 1.0 / 60.0);
        exposure.snap();
        let dark = exposure.update(night, 1.0 / 60.0);
        assert!(dark > bright * 8.0);
    }

    #[test]
    fn adaptation_moves_gradually_after_the_first_frame() {
        let mut exposure = Exposure::default();
        let first = exposure.update(0.1, 1.0 / 60.0);
        let next = exposure.update(0.01, 1.0 / 60.0);
        assert!(next > first && next < first * 2.0);
    }
}
