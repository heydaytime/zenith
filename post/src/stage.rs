use zenith_core::Gpu;
use zenith_core::graph::{
    ByParity, ColorLoad, Pass, PassCx, PassError, PassIo, ResizeCx, TargetId,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::shader;
use zenith_core::wgpu;

use crate::common::{self, Bind, FRAGMENT};

pub(crate) const PARAMS_BINDING: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Binding {
    Color(u32, TargetId),
    Exact(u32, TargetId),
    Depth(u32, TargetId),
}

impl Binding {
    fn parts(self) -> (u32, TargetId) {
        let (Self::Color(binding, target)
        | Self::Exact(binding, target)
        | Self::Depth(binding, target)) = self;
        (binding, target)
    }
}

#[derive(Debug)]
pub(crate) struct StageDesc<'a> {
    pub label: &'static str,
    pub shader: &'a [&'a str],
    pub entry: &'a str,
    pub reads: Vec<Binding>,
    pub writes: Vec<TargetId>,
    pub formats: &'a [wgpu::TextureFormat],
}

#[derive(Debug)]
pub(crate) struct Stage {
    pub label: &'static str,
    reads: Vec<Binding>,
    writes: Vec<TargetId>,
    params: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    pipeline: RenderPipeline,
    group: Option<ByParity<wgpu::BindGroup>>,
}

impl Stage {
    pub(crate) fn new(gpu: &Gpu, desc: StageDesc<'_>, params: wgpu::Buffer) -> Self {
        let mut entries: Vec<wgpu::BindGroupLayoutEntry> = desc
            .reads
            .iter()
            .map(|read| match read {
                Binding::Color(binding, _) => common::texture_entry(*binding, FRAGMENT),
                Binding::Exact(binding, _) => common::exact_entry(*binding, FRAGMENT),
                Binding::Depth(binding, _) => common::depth_entry(*binding, FRAGMENT),
            })
            .collect();
        entries.push(common::uniform_entry(PARAMS_BINDING, FRAGMENT));
        let layout = common::layout(gpu, desc.label, &entries);
        let module = common::module(gpu, desc.label, desc.shader);
        let pipeline_layout = shader::pipeline_layout(gpu, desc.label, &[&layout]);
        let pipeline = common::fullscreen(
            gpu,
            desc.label,
            &pipeline_layout,
            &module,
            desc.entry,
            desc.formats,
        );
        Self {
            label: desc.label,
            reads: desc.reads,
            writes: desc.writes,
            params,
            layout,
            pipeline,
            group: None,
        }
    }

    pub(crate) fn declare(&self, io: &mut PassIo) {
        for write in &self.writes {
            io.color(*write, ColorLoad::Clear(wgpu::Color::TRANSPARENT));
        }
        for read in &self.reads {
            io.sample(read.parts().1);
        }
    }

    pub(crate) fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let group = cx.by_parity(|targets| {
            let mut resources: Vec<(u32, Bind<'_>)> = self
                .reads
                .iter()
                .map(|read| {
                    let (binding, target) = read.parts();
                    (binding, Bind::View(targets.view(target)))
                })
                .collect();
            resources.push((PARAMS_BINDING, Bind::Buffer(&self.params)));
            Ok(common::group_at(
                cx.gpu,
                self.label,
                &self.layout,
                &resources,
            ))
        })?;
        self.group = Some(group);
        Ok(())
    }

    pub(crate) fn draw(&self, cx: &mut PassCx<'_>) -> Result<(), PassError> {
        let Some(group) = &self.group else {
            return Err(cx.fail("executed before resize built its bind group"));
        };
        let group = group.get(cx.targets);
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.fullscreen();
        Ok(())
    }
}

#[derive(Debug)]
pub struct StagePass {
    stage: Stage,
}

impl StagePass {
    pub(crate) fn new(stage: Stage) -> Self {
        Self { stage }
    }
}

impl<W> Pass<W> for StagePass {
    fn name(&self) -> &'static str {
        self.stage.label
    }

    fn declare(&self, io: &mut PassIo) {
        self.stage.declare(io);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.stage.resize(cx)
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &W) -> Result<(), PassError> {
        self.stage.draw(cx)
    }
}
