use zenith_core::glam::UVec2;

use crate::forces::{ForceRecord, MAX_FORCES};
use crate::ramp::{ColorRamp, MAX_STOPS};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SimUniform {
    pub counts: [u32; 4],
    pub timing: [f32; 4],
    pub shapes: [u32; 4],
    pub path: [f32; 4],
    pub rates: [f32; 4],
    pub impulse: ForceRecord,
    pub forces: [ForceRecord; MAX_FORCES],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SpriteUniform {
    pub ramp: [[f32; 4]; MAX_STOPS],
    pub info: [u32; 4],
    pub sizing: [f32; 4],
    pub coloring: [f32; 4],
    pub near_fade: [f32; 4],
    pub depth_fade: [f32; 4],
    pub splat: [f32; 4],
    pub resolve: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PageUniform {
    pub base: u32,
    pub count: u32,
    pub pad: [u32; 2],
}

pub const MAX_SPLAT_LEVELS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelBlend {
    pub decay: f32,
    pub gain: f32,
}

impl LevelBlend {
    pub fn new(trails: f32, smoothing: f32) -> Self {
        let trails = trails.clamp(0.0, 0.99);
        let smoothing = smoothing.clamp(0.0, 0.95);
        Self {
            decay: 1.0 - (1.0 - trails) * (1.0 - smoothing),
            gain: 1.0 - smoothing,
        }
    }
}
pub const SPLAT_FIXED_SCALE: f32 = 8192.0;

pub(crate) fn accumulation_words(extent: UVec2) -> u32 {
    extent.x.div_ceil(2) * extent.y.div_ceil(2) * 12
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SplatUniform {
    pub levels: [[u32; 4]; MAX_SPLAT_LEVELS],
    pub decay: [f32; MAX_SPLAT_LEVELS],
    pub gain: [f32; MAX_SPLAT_LEVELS],
    pub info: [u32; 4],
    pub scale: [f32; 4],
}

impl SplatUniform {
    pub fn new(extents: &[UVec2], blending: &[LevelBlend]) -> Self {
        let mut levels = [[0; 4]; MAX_SPLAT_LEVELS];
        let mut decay = [0.0; MAX_SPLAT_LEVELS];
        let mut gain = [1.0; MAX_SPLAT_LEVELS];
        let mut base = 0;
        for (level, extent) in levels.iter_mut().zip(extents) {
            *level = [extent.x, extent.y, extent.x.div_ceil(2), base];
            base += accumulation_words(*extent);
        }
        for ((decay, gain), blend) in decay.iter_mut().zip(&mut gain).zip(blending) {
            *decay = blend.decay;
            *gain = blend.gain;
        }
        Self {
            levels,
            decay,
            gain,
            info: [extents.len().min(MAX_SPLAT_LEVELS) as u32, 0, 0, 0],
            scale: [SPLAT_FIXED_SCALE, SPLAT_FIXED_SCALE.recip(), 0.0, 0.0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteSettings {
    pub radius: f32,
    pub min_pixels: f32,
    pub max_pixels_per_size: f32,
    pub intensity: f32,
    pub heat_weight: f32,
    pub speed_weight: f32,
    pub coordinate_offset: f32,
    pub flux_exponent: f32,
    pub absorption: f32,
    pub splat_pixels: f32,
    pub haze_bias: f32,
    pub diffuse_size: f32,
    pub flux_cap_pixels: f32,
    pub resolve_pixels: [f32; 2],
    pub fade_pixels: [f32; 2],
    pub near_fade: [f32; 2],
    pub depth_fade: [f32; 3],
    pub ramp: ColorRamp,
}

impl Default for SpriteSettings {
    fn default() -> Self {
        Self {
            radius: 0.01,
            min_pixels: 1.25,
            max_pixels_per_size: 8.0,
            intensity: 1.0,
            heat_weight: 1.0,
            speed_weight: 0.0,
            coordinate_offset: 0.0,
            flux_exponent: 0.0,
            absorption: 1.0,
            splat_pixels: 1.0,
            haze_bias: 0.0,
            diffuse_size: f32::MAX,
            flux_cap_pixels: f32::INFINITY,
            resolve_pixels: [-2.0, -1.0],
            fade_pixels: [1.0e6, 2.0e6],
            near_fade: [0.05, 0.5],
            depth_fade: [1.0e6, 2.0e6, 1.0],
            ramp: ColorRamp::white(),
        }
    }
}

impl SpriteSettings {
    pub(crate) fn uniform(&self) -> SpriteUniform {
        let (ramp, stops) = self.ramp.packed();
        SpriteUniform {
            ramp,
            info: [stops, 0, 0, 0],
            sizing: [
                self.radius,
                self.min_pixels,
                self.max_pixels_per_size,
                self.intensity,
            ],
            coloring: [
                self.heat_weight,
                self.speed_weight,
                self.coordinate_offset,
                self.flux_exponent,
            ],
            near_fade: [
                self.near_fade[0],
                self.near_fade[1],
                self.flux_cap_pixels.powi(-2),
                0.0,
            ],
            depth_fade: [
                self.depth_fade[0],
                self.depth_fade[1],
                self.depth_fade[2],
                0.0,
            ],
            splat: [
                self.splat_pixels,
                self.haze_bias,
                self.absorption,
                self.diffuse_size,
            ],
            resolve: [
                self.resolve_pixels[0],
                self.resolve_pixels[1],
                self.fade_pixels[0],
                self.fade_pixels[1],
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Morph {
    pub from: u32,
    pub to: u32,
    pub progress: f32,
    pub stagger: f32,
    pub swirl: f32,
    pub lift: f32,
    pub wave: f32,
}

impl Morph {
    pub fn settled(shape: u32) -> Self {
        Self {
            from: shape,
            to: shape,
            progress: 1.0,
            stagger: 0.0,
            swirl: 0.0,
            lift: 0.0,
            wave: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dynamics {
    pub max_speed: f32,
    pub heat_rate: f32,
    pub size_rate: f32,
}

impl Default for Dynamics {
    fn default() -> Self {
        Self {
            max_speed: 40.0,
            heat_rate: 1.5,
            size_rate: 4.0,
        }
    }
}

pub(crate) fn blend_rate(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate.max(0.0) * dt).exp()
}
