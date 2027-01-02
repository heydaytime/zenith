use zenith_core::Gpu;
use zenith_core::graph::{
    ByParity, ColorLoad, Graph, Pass, PassCx, PassError, PassHandle, PassIo, ResizeCx, TargetId,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::shader;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::wgpu;

use crate::common::{self, Bind, FRAGMENT, Getter};

pub(crate) const PARTS: [&str; 2] = [shader::FULLSCREEN, include_str!("accumulate.wgsl")];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AccumulateSettings {
    pub first: bool,
    pub weight: f32,
    pub brightest: f32,
}

#[derive(Debug)]
pub struct Accumulate<W> {
    settings: Getter<W, AccumulateSettings>,
    input: TargetId,
    layout: wgpu::BindGroupLayout,
    share: TrackedBuffer,
    replace: RenderPipeline,
    add: RenderPipeline,
    group: Option<ByParity<wgpu::BindGroup>>,
}

impl<W: 'static> Accumulate<W> {
    pub fn add(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        input: TargetId,
        settings: Getter<W, AccumulateSettings>,
    ) -> PassHandle<Self> {
        let layout = common::layout(
            gpu,
            "accumulate",
            &[
                common::exact_entry(0, FRAGMENT),
                common::uniform_entry(1, FRAGMENT),
            ],
        );
        let pipeline_layout = shader::pipeline_layout(gpu, "accumulate", &[&layout]);
        let module = common::module(gpu, "accumulate", &PARTS);
        let format = graph.output_format();
        let pipeline = |blend| {
            shader::fullscreen_pipeline(
                gpu,
                &shader::FullscreenPipeline {
                    label: "accumulate",
                    layout: &pipeline_layout,
                    module: &module,
                    fragment_entry: "accumulate",
                    formats: &[format],
                    blend,
                },
            )
        };
        let (replace, add) = (pipeline(None), pipeline(Some(shader::ADDITIVE)));
        graph.add_pass(Self {
            settings,
            input,
            layout,
            share: common::uniform::<[f32; 4]>(gpu, "accumulate.share"),
            replace,
            add,
            group: None,
        })
    }
}

impl<W: 'static> Pass<W> for Accumulate<W> {
    fn name(&self) -> &'static str {
        "accumulate"
    }

    fn declare(&self, io: &mut PassIo) {
        io.output(ColorLoad::Load).sample(self.input);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.group = Some(cx.by_parity(|targets| {
            Ok(common::group(
                cx.gpu,
                "accumulate",
                &self.layout,
                &[
                    Bind::View(targets.view(self.input)),
                    Bind::Buffer(&self.share),
                ],
            ))
        })?);
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let Some(group) = &self.group else {
            return Err(cx.fail("executed before resize built its bind group"));
        };
        let settings = (self.settings)(world);
        common::write(
            cx.gpu,
            &self.share,
            &[settings.weight, settings.brightest, 0.0, 0.0],
        );
        let group = group.get(cx.targets);
        let pipeline = if settings.first {
            &self.replace
        } else {
            &self.add
        };
        let raster = cx.raster()?;
        raster.set_pipeline(pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.fullscreen();
        Ok(())
    }
}
