use zenith_core::Gpu;
use zenith_core::graph::{
    Graph, Pass, PassCx, PassError, PassHandle, PassIo, ResizeCx, TargetDesc, TargetId, TargetSize,
};
use zenith_core::shader;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::wgpu;

use crate::common::{self, Getter};
use crate::stage::{Binding, Stage, StageDesc, StagePass};

const COMMON: &str = include_str!("ao_common.wgsl");
const MAIN: &str = include_str!("ao_main.wgsl");
const NORMALS_FROM_DEPTH: &str = include_str!("ao_normals_depth.wgsl");
const NORMALS_GIVEN: &str = include_str!("ao_normals_given.wgsl");
const FILTER: &str = include_str!("ao_filter.wgsl");
const UPSAMPLE: &str = include_str!("ao_upsample.wgsl");
const COMPOSITE: &str = include_str!("ao_composite.wgsl");

const RAW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
pub const AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

pub(crate) fn main_parts(given_normals: bool) -> [&'static str; 5] {
    let normals = if given_normals {
        NORMALS_GIVEN
    } else {
        NORMALS_FROM_DEPTH
    };
    [shader::GLOBALS, shader::FULLSCREEN, COMMON, normals, MAIN]
}

pub(crate) fn stage_parts(stage: &'static str) -> [&'static str; 4] {
    [shader::GLOBALS, shader::FULLSCREEN, COMMON, stage]
}

#[cfg(test)]
pub(crate) const STAGES: [&str; 3] = [FILTER, UPSAMPLE, COMPOSITE];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AoSettings {
    pub radius: f32,
    pub falloff: f32,
    pub power: f32,
    pub slices: u32,
    pub steps: u32,
    pub max_radius: f32,
}

impl Default for AoSettings {
    fn default() -> Self {
        Self {
            radius: 0.6,
            falloff: 0.6,
            power: 1.5,
            slices: 3,
            steps: 4,
            max_radius: 0.12,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AoInputs {
    pub depth: TargetId,
    pub normals: Option<TargetId>,
}

#[derive(Debug)]
pub struct AoOutput<W> {
    pub pass: PassHandle<Gtao<W>>,
    pub ao: TargetId,
    params: wgpu::Buffer,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    radius: f32,
    falloff: f32,
    power: f32,
    max_radius_px: f32,
    slices: f32,
    steps: f32,
    pad: [f32; 2],
    full_size: [f32; 2],
    half_size: [f32; 2],
}

#[derive(Debug)]
pub struct Gtao<W> {
    settings: Getter<W, AoSettings>,
    depth: TargetId,
    raw: TargetId,
    params: TrackedBuffer,
    stage: Stage,
    sizes: ([f32; 2], [f32; 2]),
}

impl<W: 'static> Gtao<W> {
    pub fn add(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        inputs: AoInputs,
        settings: Getter<W, AoSettings>,
    ) -> AoOutput<W> {
        let raw = graph.transient(TargetDesc::new(
            "ao.raw",
            RAW_FORMAT,
            TargetSize::Render(0.5),
        ));
        let across = graph.transient(TargetDesc::new(
            "ao.across",
            RAW_FORMAT,
            TargetSize::Render(0.5),
        ));
        let filtered = graph.transient(TargetDesc::new(
            "ao.filtered",
            RAW_FORMAT,
            TargetSize::Render(0.5),
        ));
        let ao = graph.transient(TargetDesc::new("ao", AO_FORMAT, TargetSize::Render(1.0)));
        let params = common::uniform::<Params>(gpu, "ao.params");
        let buffer: wgpu::Buffer = (*params).clone();
        let mut reads = vec![Binding::Depth(0, inputs.depth)];
        if let Some(normals) = inputs.normals {
            reads.push(Binding::Color(1, normals));
        }
        let main = Stage::new(
            gpu,
            StageDesc {
                label: "ao.gtao",
                shader: &main_parts(inputs.normals.is_some()),
                entry: "gtao",
                reads,
                writes: vec![raw],
                formats: &[RAW_FORMAT],
            },
            buffer.clone(),
        );
        let denoise = |label, entry, read, write| {
            Stage::new(
                gpu,
                StageDesc {
                    label,
                    shader: &stage_parts(FILTER),
                    entry,
                    reads: vec![Binding::Color(0, read)],
                    writes: vec![write],
                    formats: &[RAW_FORMAT],
                },
                buffer.clone(),
            )
        };
        let denoise_x = denoise("ao.denoise_x", "denoise_x", raw, across);
        let denoise_y = denoise("ao.denoise_y", "denoise_y", across, filtered);
        let upsample = Stage::new(
            gpu,
            StageDesc {
                label: "ao.upsample",
                shader: &stage_parts(UPSAMPLE),
                entry: "upsample",
                reads: vec![Binding::Color(0, filtered), Binding::Depth(1, inputs.depth)],
                writes: vec![ao],
                formats: &[AO_FORMAT],
            },
            buffer.clone(),
        );
        let pass = graph.add_pass(Self {
            settings,
            depth: inputs.depth,
            raw,
            params,
            stage: main,
            sizes: ([1.0; 2], [1.0; 2]),
        });
        graph.add_pass(StagePass::new(denoise_x));
        graph.add_pass(StagePass::new(denoise_y));
        graph.add_pass(StagePass::new(upsample));
        AoOutput {
            pass,
            ao,
            params: buffer,
        }
    }

    fn params(&self, settings: &AoSettings) -> Params {
        let (full_size, half_size) = self.sizes;
        Params {
            radius: settings.radius.max(1e-3),
            falloff: settings.falloff.clamp(0.05, 1.0),
            power: settings.power.max(0.0),
            max_radius_px: (settings.max_radius * full_size[1]).max(1.0),
            slices: settings.slices.max(1) as f32,
            steps: settings.steps.max(1) as f32,
            pad: [0.0; 2],
            full_size,
            half_size,
        }
    }
}

impl<W: 'static> Pass<W> for Gtao<W> {
    fn name(&self) -> &'static str {
        self.stage.label
    }

    fn declare(&self, io: &mut PassIo) {
        self.stage.declare(io);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.sizes = (
            common::extent_of(cx.targets, self.depth),
            common::extent_of(cx.targets, self.raw),
        );
        self.stage.resize(cx)
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let settings = (self.settings)(world);
        common::write(cx.gpu, &self.params, &self.params(&settings));
        self.stage.draw(cx)
    }
}

#[derive(Debug)]
pub struct AoComposite;

impl AoComposite {
    pub fn add<W: 'static>(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        color: TargetId,
        ao: &AoOutput<W>,
    ) -> TargetId {
        let output = graph.transient(TargetDesc::new(
            "ao.composite",
            gpu.hdr_format(),
            TargetSize::Render(1.0),
        ));
        let stage = Stage::new(
            gpu,
            StageDesc {
                label: "ao.composite",
                shader: &stage_parts(COMPOSITE),
                entry: "composite",
                reads: vec![Binding::Color(0, color), Binding::Color(1, ao.ao)],
                writes: vec![output],
                formats: &[gpu.hdr_format()],
            },
            ao.params.clone(),
        );
        graph.add_pass(StagePass::new(stage));
        output
    }
}
