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
const FAR: &str = include_str!("ao_far.wgsl");
const FILTER: &str = include_str!("ao_filter.wgsl");
pub const AO_READ: &str = include_str!("ao_read.wgsl");
const UPSAMPLE: &str = include_str!("ao_upsample.wgsl");
const COMPOSITE: &str = include_str!("ao_composite.wgsl");

const FAR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
pub const HALF_AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
pub const AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

pub(crate) fn main_parts(given_normals: bool) -> [&'static str; 5] {
    let normals = if given_normals {
        NORMALS_GIVEN
    } else {
        NORMALS_FROM_DEPTH
    };
    [shader::GLOBALS, shader::FULLSCREEN, COMMON, normals, MAIN]
}

pub(crate) fn far_parts() -> [&'static str; 4] {
    [shader::GLOBALS, shader::FULLSCREEN, COMMON, FAR]
}

pub(crate) fn filter_parts() -> [&'static str; 4] {
    [shader::GLOBALS, shader::FULLSCREEN, COMMON, FILTER]
}

pub(crate) fn reading_parts(stage: &'static str) -> [&'static str; 4] {
    [shader::GLOBALS, shader::FULLSCREEN, AO_READ, stage]
}

#[cfg(test)]
pub(crate) const READERS: [&str; 2] = [UPSAMPLE, COMPOSITE];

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
pub struct HalfAo<W> {
    pub pass: PassHandle<Gtao<W>>,
    pub visibility: TargetId,
    depth: TargetId,
    params: wgpu::Buffer,
}

#[derive(Debug)]
pub struct AoOutput<W> {
    pub pass: PassHandle<Gtao<W>>,
    pub ao: TargetId,
}

impl<W> HalfAo<W> {
    fn reads(&self) -> Vec<Binding> {
        vec![
            Binding::Color(0, self.visibility),
            Binding::Depth(1, self.depth),
        ]
    }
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
        let half = Self::add_half(graph, gpu, inputs, settings);
        let ao = graph.transient(TargetDesc::new("ao", AO_FORMAT, TargetSize::Render(1.0)));
        let upsample = Stage::new(
            gpu,
            StageDesc {
                label: "ao.upsample",
                shader: &reading_parts(UPSAMPLE),
                entry: "upsample",
                reads: half.reads(),
                writes: vec![ao],
                formats: &[AO_FORMAT],
            },
            half.params,
        );
        graph.add_pass(StagePass::new(upsample));
        AoOutput {
            pass: half.pass,
            ao,
        }
    }

    pub fn add_half(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        inputs: AoInputs,
        settings: Getter<W, AoSettings>,
    ) -> HalfAo<W> {
        let far = graph.transient(TargetDesc::new(
            "ao.far",
            FAR_FORMAT,
            TargetSize::Render(0.25),
        ));
        let raw = graph.transient(TargetDesc::new(
            "ao.raw",
            HALF_AO_FORMAT,
            TargetSize::Render(0.5),
        ));
        let across = graph.transient(TargetDesc::new(
            "ao.across",
            HALF_AO_FORMAT,
            TargetSize::Render(0.5),
        ));
        let filtered = graph.transient(TargetDesc::new(
            "ao.filtered",
            HALF_AO_FORMAT,
            TargetSize::Render(0.5),
        ));
        let params = common::uniform::<Params>(gpu, "ao.params");
        let buffer: wgpu::Buffer = (*params).clone();
        let far_depth = Stage::new(
            gpu,
            StageDesc {
                label: "ao.far",
                shader: &far_parts(),
                entry: "far_depth",
                reads: vec![Binding::Depth(0, inputs.depth)],
                writes: vec![far],
                formats: &[FAR_FORMAT],
            },
            buffer.clone(),
        );
        let mut reads = vec![Binding::Depth(0, inputs.depth), Binding::Exact(2, far)];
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
                formats: &[HALF_AO_FORMAT],
            },
            buffer.clone(),
        );
        let denoise = |label, entry, read, write| {
            Stage::new(
                gpu,
                StageDesc {
                    label,
                    shader: &filter_parts(),
                    entry,
                    reads: vec![Binding::Color(0, read)],
                    writes: vec![write],
                    formats: &[HALF_AO_FORMAT],
                },
                buffer.clone(),
            )
        };
        let denoise_x = denoise("ao.denoise_x", "denoise_x", raw, across);
        let denoise_y = denoise("ao.denoise_y", "denoise_y", across, filtered);
        graph.add_pass(StagePass::new(far_depth));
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
        HalfAo {
            pass,
            visibility: filtered,
            depth: inputs.depth,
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
        ao: HalfAo<W>,
    ) -> TargetId {
        let output = graph.transient(TargetDesc::new(
            "ao.composite",
            gpu.hdr_format(),
            TargetSize::Render(1.0),
        ));
        let mut reads = ao.reads();
        reads.push(Binding::Color(2, color));
        let stage = Stage::new(
            gpu,
            StageDesc {
                label: "ao.composite",
                shader: &reading_parts(COMPOSITE),
                entry: "composite",
                reads,
                writes: vec![output],
                formats: &[gpu.hdr_format()],
            },
            ao.params,
        );
        graph.add_pass(StagePass::new(stage));
        output
    }
}
