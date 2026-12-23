use zenith_core::Gpu;
use zenith_core::graph::{
    ColorLoad, Graph, Pass, PassCx, PassError, PassHandle, PassIo, ResizeCx, TargetDesc, TargetId,
    TargetSize,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::shader;
use zenith_core::texture::GpuTexture;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::wgpu;

use crate::common::{self, Bind, FRAGMENT, Getter, LDR_FORMAT};
use crate::finish::FinishSettings;
use crate::grain::{self, GRAIN, GRAIN_BINDING};
use crate::stage::{Binding, PARAMS_BINDING, Stage, StageDesc};

const EASU: &str = include_str!("easu.wgsl");
const RCAS: &str = include_str!("rcas.wgsl");

pub(crate) fn easu_parts() -> [&'static str; 3] {
    [shader::GLOBALS, shader::FULLSCREEN, EASU]
}

pub(crate) fn rcas_parts() -> [&'static str; 6] {
    [
        shader::GLOBALS,
        shader::FULLSCREEN,
        shader::COLOR,
        shader::MATH,
        GRAIN,
        RCAS,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SharpenSettings {
    pub sharpness: f32,
}

impl Default for SharpenSettings {
    fn default() -> Self {
        Self { sharpness: 0.8 }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct EasuParams {
    source_size: [f32; 2],
    output_size: [f32; 2],
}

#[derive(Debug)]
pub struct Easu {
    stage: Stage,
    source: TargetId,
    output: TargetId,
    params: TrackedBuffer,
}

impl Easu {
    pub fn add<W: 'static>(graph: &mut Graph<W>, gpu: &Gpu, ldr: TargetId) -> TargetId {
        let output = graph.transient(TargetDesc::new(
            "easu.color",
            LDR_FORMAT,
            TargetSize::Output(1.0),
        ));
        let params = common::uniform::<EasuParams>(gpu, "easu.params");
        let stage = Stage::new(
            gpu,
            StageDesc {
                label: "easu",
                shader: &easu_parts(),
                entry: "easu_upscale",
                reads: vec![Binding::Color(0, ldr)],
                writes: vec![output],
                formats: &[LDR_FORMAT],
            },
            (*params).clone(),
        );
        graph.add_pass(Self {
            stage,
            source: ldr,
            output,
            params,
        });
        output
    }
}

impl<W> Pass<W> for Easu {
    fn name(&self) -> &'static str {
        self.stage.label
    }

    fn declare(&self, io: &mut PassIo) {
        self.stage.declare(io);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let params = EasuParams {
            source_size: common::extent_of(cx.targets, self.source),
            output_size: common::extent_of(cx.targets, self.output),
        };
        common::write(cx.gpu, &self.params, &params);
        self.stage.resize(cx)
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &W) -> Result<(), PassError> {
        self.stage.draw(cx)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct RcasParams {
    sharpness: f32,
    grain: f32,
    grain_size: f32,
    dither: f32,
    srgb_target: u32,
    pad: [u32; 3],
}

#[derive(Debug)]
pub struct Rcas<W> {
    sharpen: Getter<W, SharpenSettings>,
    finish: Getter<W, FinishSettings>,
    source: TargetId,
    layout: wgpu::BindGroupLayout,
    params: TrackedBuffer,
    grain: GpuTexture,
    format: wgpu::TextureFormat,
    pipeline: RenderPipeline,
    group: Option<wgpu::BindGroup>,
}

impl<W: 'static> Rcas<W> {
    pub fn add(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        source: TargetId,
        sharpen: Getter<W, SharpenSettings>,
        finish: Getter<W, FinishSettings>,
    ) -> PassHandle<Self> {
        let layout = common::layout(
            gpu,
            "rcas",
            &[
                common::texture_entry(0, FRAGMENT),
                common::texture_entry(GRAIN_BINDING, FRAGMENT),
                common::uniform_entry(PARAMS_BINDING, FRAGMENT),
            ],
        );
        let pipeline_layout = shader::pipeline_layout(gpu, "rcas", &[&layout]);
        let module = common::module(gpu, "rcas", &rcas_parts());
        let format = graph.output_format();
        let pipeline = common::fullscreen(
            gpu,
            "rcas",
            &pipeline_layout,
            &module,
            "rcas_sharpen",
            &[format],
        );
        graph.add_pass(Self {
            sharpen,
            finish,
            source,
            layout,
            params: common::uniform::<RcasParams>(gpu, "rcas.params"),
            grain: grain::lattice(gpu),
            format,
            pipeline,
            group: None,
        })
    }
}

impl<W: 'static> Pass<W> for Rcas<W> {
    fn name(&self) -> &'static str {
        "rcas"
    }

    fn declare(&self, io: &mut PassIo) {
        io.output(ColorLoad::Clear(wgpu::Color::BLACK))
            .sample(self.source);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.group = Some(common::group_at(
            cx.gpu,
            "rcas",
            &self.layout,
            &[
                (0, Bind::View(cx.view(self.source)?)),
                (GRAIN_BINDING, Bind::View(&self.grain.view)),
                (PARAMS_BINDING, Bind::Buffer(&self.params)),
            ],
        ));
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let Some(group) = &self.group else {
            return Err(cx.fail("executed before resize built its bind group"));
        };
        let sharpen = (self.sharpen)(world);
        let finish = (self.finish)(world);
        let params = RcasParams {
            sharpness: sharpen.sharpness.clamp(0.0, 1.0),
            grain: finish.grain.intensity.max(0.0),
            grain_size: finish.grain.size.max(1.0),
            dither: if finish.dither { 1.0 } else { 0.0 },
            srgb_target: u32::from(self.format.has_srgb_suffix()),
            pad: [0; 3],
        };
        common::write(cx.gpu, &self.params, &params);
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.fullscreen();
        Ok(())
    }
}
