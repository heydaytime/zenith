use zenith_core::camera::OrbitPose;
use zenith_core::glam::Vec3;
use zenith_fx::{ColorRamp, FxError, SpriteSettings};
use zenith_post::{FinishSettings, GradeSettings, LensSettings, Tonemapper};

pub const REFERENCE_COUNT: f32 = 1_048_576.0;
pub const BASE_INTENSITY: f32 = 0.2;

pub fn palette() -> Result<ColorRamp, FxError> {
    ColorRamp::new(&[
        (0.0, Vec3::new(0.5, 0.06, 0.05)),
        (0.14, Vec3::new(1.0, 0.2, 0.42)),
        (0.28, Vec3::new(0.55, 0.22, 1.0)),
        (0.42, Vec3::new(0.3, 0.5, 1.0)),
        (0.56, Vec3::new(0.55, 0.8, 1.0)),
        (0.7, Vec3::new(0.95, 0.95, 1.0)),
        (0.84, Vec3::new(1.0, 0.76, 0.42)),
        (1.0, Vec3::new(1.0, 0.42, 0.16)),
    ])
}

pub fn finish() -> FinishSettings {
    FinishSettings {
        exposure: 0.6,
        tonemapper: Tonemapper::AgX,
        bloom_strength: 0.22,
        dither: true,
        grade: GradeSettings {
            contrast: 1.08,
            saturation: 1.35,
            ..GradeSettings::default()
        },
        lens: LensSettings {
            chromatic_aberration: 0.0,
            vignette: 0.32,
        },
        ..FinishSettings::default()
    }
}

pub const DUST: f32 = 1.0;

pub fn sprites(
    count: u32,
    brightness: f32,
    size: f32,
    dust: f32,
) -> Result<SpriteSettings, FxError> {
    Ok(SpriteSettings {
        radius: 0.011 * size,
        min_pixels: 1.5,
        max_pixels_per_size: 1.6,
        intensity: BASE_INTENSITY * brightness * REFERENCE_COUNT / count as f32,
        heat_weight: 1.0,
        speed_weight: 0.0,
        coordinate_offset: 0.0,
        flux_exponent: 1.0,
        absorption: dust,
        splat_pixels: 1.5,
        haze_bias: 0.0,
        diffuse_size: 3.3,
        flux_cap_pixels: 4.0,
        resolve_pixels: [2.5, 7.0],
        fade_pixels: [28.0, 90.0],
        near_fade: [0.4, 2.5],
        depth_fade: [14.0, 40.0, 0.55],
        ramp: palette()?,
    })
}

pub const VIEWS: [OrbitPose; 5] = [
    OrbitPose {
        target: Vec3::ZERO,
        distance: 14.5,
        yaw: 0.55,
        pitch: 0.46,
    },
    OrbitPose {
        target: Vec3::ZERO,
        distance: 15.5,
        yaw: 0.0,
        pitch: 1.5,
    },
    OrbitPose {
        target: Vec3::ZERO,
        distance: 13.5,
        yaw: 1.2,
        pitch: 0.05,
    },
    OrbitPose {
        target: Vec3::new(1.8, -0.2, 1.4),
        distance: 4.2,
        yaw: 2.4,
        pitch: 0.22,
    },
    OrbitPose {
        target: Vec3::ZERO,
        distance: 28.0,
        yaw: -0.7,
        pitch: 0.62,
    },
];
