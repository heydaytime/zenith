use zenith_core::Gpu;
use zenith_core::glam::Vec3;
use zenith_core::graph::{
    ByParity, ColorLoad, Graph, Pass, PassCx, PassError, PassHandle, PassIo, ResizeCx, TargetId,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::shader;
use zenith_core::texture::GpuTexture;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::wgpu;

use crate::common::{self, Bind, FRAGMENT, Getter, LDR_FORMAT};
use crate::exposure::{EXPOSURE_READ, ExposureBuffer, NO_EXPOSURE};
use crate::grain::{self, GRAIN, GRAIN_BINDING};
use crate::tonemap::CURVES;
use crate::{TonemapSettings, Tonemapper};

const SOURCE: &str = include_str!("finish.wgsl");

pub(crate) const OPAQUE_OUTPUT: &str =
    "const ALPHA_OUTPUT: bool = false;\nfn scene_alpha(uv: vec2f) -> f32 { return 1.0; }";
pub(crate) const ALPHA_IN_COLOR: &str = "const ALPHA_OUTPUT: bool = true;\nfn scene_alpha(uv: vec2f) -> f32 { return clamp(textureSampleLevel(scene, linear_clamp, uv, 0.0).a, 0.0, 1.0); }";
pub(crate) const ALPHA_IN_TARGET: &str = "const ALPHA_OUTPUT: bool = true;\n@group(1) @binding(4) var alpha_source: texture_2d<f32>;\nfn scene_alpha(uv: vec2f) -> f32 { return clamp(textureSampleLevel(alpha_source, linear_clamp, uv, 0.0).r, 0.0, 1.0); }";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinishAlpha {
    Opaque,
    InColor,
    InTarget(TargetId),
}

impl FinishAlpha {
    fn shader(self) -> &'static str {
        match self {
            Self::Opaque => OPAQUE_OUTPUT,
            Self::InColor => ALPHA_IN_COLOR,
            Self::InTarget(_) => ALPHA_IN_TARGET,
        }
    }
}

pub(crate) fn shader_parts(auto_exposure: bool, alpha: &'static str) -> [&'static str; 9] {
    [
        shader::GLOBALS,
        shader::FULLSCREEN,
        shader::COLOR,
        shader::MATH,
        CURVES,
        GRAIN,
        if auto_exposure {
            EXPOSURE_READ
        } else {
            NO_EXPOSURE
        },
        alpha,
        SOURCE,
    ]
}

const CHROMATIC_SCALE: f32 = 0.01;

const D65_LMS: Vec3 = Vec3::new(0.949_237, 1.035_42, 1.087_28);

pub fn white_balance(temperature: f32, tint: f32) -> Vec3 {
    let t1 = temperature / 65.0;
    let t2 = tint / 65.0;
    let x = 0.312_71 - t1 * if t1 < 0.0 { 0.1 } else { 0.05 };
    let y = 2.87 * x - 3.0 * x * x - 0.275_095_07 + t2 * 0.05;
    let big_x = x / y;
    let big_z = (1.0 - x - y) / y;
    let lms = Vec3::new(
        0.7328 * big_x + 0.4296 - 0.1624 * big_z,
        -0.7036 * big_x + 1.6975 + 0.0061 * big_z,
        0.0030 * big_x + 0.0136 + 0.9834 * big_z,
    );
    D65_LMS / lms
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradeSettings {
    pub temperature: f32,
    pub tint: f32,
    pub lift: Vec3,
    pub gamma: Vec3,
    pub gain: Vec3,
    pub contrast: f32,
    pub saturation: f32,
}

impl Default for GradeSettings {
    fn default() -> Self {
        Self {
            temperature: 0.0,
            tint: 0.0,
            lift: Vec3::ZERO,
            gamma: Vec3::ONE,
            gain: Vec3::ONE,
            contrast: 1.0,
            saturation: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensSettings {
    pub chromatic_aberration: f32,
    pub vignette: f32,
}

impl Default for LensSettings {
    fn default() -> Self {
        Self {
            chromatic_aberration: 0.0,
            vignette: 0.35,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrainSettings {
    pub intensity: f32,
    pub size: f32,
}

impl Default for GrainSettings {
    fn default() -> Self {
        Self {
            intensity: 0.0,
            size: 1.6,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FinishSettings {
    pub exposure: f32,
    pub tonemapper: Tonemapper,
    pub bloom_strength: f32,
    pub dither: bool,
    pub grade: GradeSettings,
    pub lens: LensSettings,
    pub grain: GrainSettings,
}

impl Default for FinishSettings {
    fn default() -> Self {
        Self::from(TonemapSettings::default())
    }
}

impl From<TonemapSettings> for FinishSettings {
    fn from(tonemap: TonemapSettings) -> Self {
        Self {
            exposure: tonemap.exposure,
            tonemapper: tonemap.tonemapper,
            bloom_strength: tonemap.bloom_strength,
            dither: tonemap.dither,
            grade: GradeSettings::default(),
            lens: LensSettings {
                chromatic_aberration: 0.0,
                vignette: tonemap.vignette,
            },
            grain: GrainSettings::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinishTarget {
    Output,
    Ldr(TargetId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FinishInputs {
    pub color: TargetId,
    pub bloom: Option<TargetId>,
    pub target: FinishTarget,
    pub alpha: FinishAlpha,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Params {
    white_balance: [f32; 4],
    lift: [f32; 4],
    power: [f32; 4],
    gain: [f32; 4],
    exposure: f32,
    bloom_strength: f32,
    curve: u32,
    vignette: f32,
    dither: f32,
    srgb_target: u32,
    final_output: u32,
    grain: f32,
    grain_size: f32,
    chromatic: f32,
    saturation: f32,
    graded: u32,
}

fn padded(value: Vec3) -> [f32; 4] {
    value.extend(0.0).to_array()
}

#[derive(Debug)]
pub struct Finish<W> {
    settings: Getter<W, FinishSettings>,
    inputs: FinishInputs,
    layout: wgpu::BindGroupLayout,
    params: TrackedBuffer,
    grain: GpuTexture,
    exposure: Option<ExposureBuffer>,
    format: wgpu::TextureFormat,
    pipeline: RenderPipeline,
    group: Option<ByParity<wgpu::BindGroup>>,
    bloom_levels: u32,
}

impl<W: 'static> Finish<W> {
    pub fn add(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        inputs: FinishInputs,
        exposure: Option<&ExposureBuffer>,
        settings: Getter<W, FinishSettings>,
    ) -> PassHandle<Self> {
        let mut entries = vec![
            common::texture_entry(0, FRAGMENT),
            common::texture_entry(1, FRAGMENT),
            common::uniform_entry(2, FRAGMENT),
            common::texture_entry(GRAIN_BINDING, FRAGMENT),
        ];
        if exposure.is_some() {
            entries.push(shader::storage_entry(3, FRAGMENT, true));
        }
        if let FinishAlpha::InTarget(_) = inputs.alpha {
            entries.push(common::texture_entry(4, FRAGMENT));
        }
        let layout = common::layout(gpu, "finish", &entries);
        let pipeline_layout = shader::pipeline_layout(gpu, "finish", &[&layout]);
        let module = common::module(
            gpu,
            "finish",
            &shader_parts(exposure.is_some(), inputs.alpha.shader()),
        );
        let format = match inputs.target {
            FinishTarget::Output => graph.output_format(),
            FinishTarget::Ldr(_) => LDR_FORMAT,
        };
        let pipeline = common::fullscreen(
            gpu,
            "finish",
            &pipeline_layout,
            &module,
            "finish",
            &[format],
        );
        graph.add_pass(Self {
            settings,
            inputs,
            layout,
            params: common::uniform::<Params>(gpu, "finish.params"),
            grain: grain::lattice(gpu),
            exposure: exposure.cloned(),
            format,
            pipeline,
            group: None,
            bloom_levels: 1,
        })
    }

    fn params(&self, settings: &FinishSettings, srgb_target: bool) -> Params {
        let bloom_strength = if self.inputs.bloom.is_some() {
            (settings.bloom_strength / self.bloom_levels as f32).min(1.0)
        } else {
            0.0
        };
        let grade = settings.grade;
        let contrast = grade.contrast.max(0.01);
        let power = Vec3::splat(contrast) / grade.gamma.max(Vec3::splat(0.01));
        Params {
            white_balance: padded(white_balance(grade.temperature, grade.tint)),
            lift: padded(grade.lift),
            power: padded(power),
            gain: padded(grade.gain.max(Vec3::ZERO)),
            exposure: settings.exposure,
            bloom_strength,
            curve: settings.tonemapper.code(),
            vignette: settings.lens.vignette,
            dither: if settings.dither { 1.0 } else { 0.0 },
            srgb_target: u32::from(srgb_target),
            final_output: u32::from(self.inputs.target == FinishTarget::Output),
            grain: settings.grain.intensity.max(0.0),
            grain_size: settings.grain.size.max(1.0),
            chromatic: settings.lens.chromatic_aberration.max(0.0) * CHROMATIC_SCALE,
            saturation: grade.saturation.max(0.0),
            graded: u32::from(grade != GradeSettings::default()),
        }
    }
}

impl<W: 'static> Pass<W> for Finish<W> {
    fn name(&self) -> &'static str {
        "finish"
    }

    fn declare(&self, io: &mut PassIo) {
        match self.inputs.target {
            FinishTarget::Output => io.output(ColorLoad::Clear(wgpu::Color::BLACK)),
            FinishTarget::Ldr(target) => io.color(target, ColorLoad::Clear(wgpu::Color::BLACK)),
        }
        .sample(self.inputs.color);
        if let FinishAlpha::InTarget(alpha) = self.inputs.alpha {
            io.sample(alpha);
        }
        if let Some(bloom) = self.inputs.bloom {
            io.sample_mip(bloom, 0);
        }
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let glow = match self.inputs.bloom {
            Some(bloom) => Some(cx.mip_view(bloom, 0)?),
            None => None,
        };
        self.bloom_levels = self
            .inputs
            .bloom
            .map_or(1, |bloom| cx.targets.mip_count(bloom));
        let group = cx.by_parity(|targets| {
            let scene = targets.view(self.inputs.color);
            let mut resources = vec![
                (0, Bind::View(scene)),
                (1, Bind::View(glow.unwrap_or(scene))),
                (2, Bind::Buffer(&self.params)),
                (GRAIN_BINDING, Bind::View(&self.grain.view)),
            ];
            if let Some(exposure) = &self.exposure {
                resources.push((3, Bind::Buffer(exposure.buffer())));
            }
            if let FinishAlpha::InTarget(alpha) = self.inputs.alpha {
                resources.push((4, Bind::View(targets.view(alpha))));
            }
            Ok(common::group_at(cx.gpu, "finish", &self.layout, &resources))
        })?;
        self.group = Some(group);
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let Some(group) = &self.group else {
            return Err(cx.fail("executed before resize built its bind group"));
        };
        let settings = (self.settings)(world);
        let params = self.params(&settings, self.format.has_srgb_suffix());
        common::write(cx.gpu, &self.params, &params);
        let group = group.get(cx.targets);
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.fullscreen();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_core::glam::Mat3;

    const LIN_TO_LMS: Mat3 = Mat3::from_cols_array(&[
        0.390_405,
        0.070_841_6,
        0.023_108_2,
        0.549_941,
        0.963_172,
        0.128_021,
        0.008_926_32,
        0.001_357_75,
        0.936_245,
    ]);

    const LMS_TO_LIN: Mat3 = Mat3::from_cols_array(&[
        2.858_47,
        -0.210_182,
        -0.041_812,
        -1.628_79,
        1.158_2,
        -0.118_169,
        -0.024_891,
        0.000_324_281,
        1.068_67,
    ]);

    #[test]
    fn neutral_white_balance_is_identity() {
        let balance = white_balance(0.0, 0.0);
        assert!(balance.distance(Vec3::ONE) < 2e-4, "{balance}");
    }

    #[test]
    fn lms_matrices_are_inverse() {
        let product = LMS_TO_LIN * LIN_TO_LMS;
        let identity = Mat3::IDENTITY;
        for (got, want) in product.to_cols_array().iter().zip(identity.to_cols_array()) {
            assert!((got - want).abs() < 2e-4, "{product}");
        }
    }

    #[test]
    fn warmer_temperature_boosts_red_over_blue() {
        let lin = |balance: Vec3| LMS_TO_LIN * (balance * (LIN_TO_LMS * Vec3::ONE));
        let warm = lin(white_balance(40.0, 0.0));
        let cool = lin(white_balance(-40.0, 0.0));
        assert!(warm.x > warm.z, "{warm}");
        assert!(cool.z > cool.x, "{cool}");
    }
}
