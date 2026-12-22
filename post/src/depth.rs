use zenith_core::Gpu;
use zenith_core::camera::DEPTH_FORMAT;
use zenith_core::graph::{
    DepthLoad, Graph, Pass, PassCx, PassError, PassIo, ResizeCx, TargetDesc, TargetId, TargetSize,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::shader;
use zenith_core::wgpu;

use crate::common::{self, Bind, FRAGMENT};

const SOURCE: &str = "@group(1) @binding(0) var msaa_depth: texture_depth_multisampled_2d;\n\n@fragment\nfn resolve_depth(in: FullscreenOut) -> @builtin(frag_depth) f32 {\n    let pixel = vec2i(in.position.xy);\n    var nearest = 0.0;\n    for (var i = 0u; i < textureNumSamples(msaa_depth); i++) {\n        nearest = max(nearest, textureLoad(msaa_depth, pixel, i));\n    }\n    return nearest;\n}\n";

pub(crate) fn shader_parts() -> [&'static str; 3] {
    [shader::GLOBALS, shader::FULLSCREEN, SOURCE]
}

#[derive(Debug)]
pub struct DepthResolve {
    source: TargetId,
    target: TargetId,
    layout: wgpu::BindGroupLayout,
    pipeline: RenderPipeline,
    group: Option<wgpu::BindGroup>,
}

impl DepthResolve {
    pub fn add<W: 'static>(graph: &mut Graph<W>, gpu: &Gpu, source: TargetId) -> TargetId {
        let target = graph.transient(TargetDesc::depth("depth.resolved", TargetSize::Render(1.0)));
        let layout = common::layout(
            gpu,
            "depth.resolve",
            &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: true,
                },
                count: None,
            }],
        );
        let module = common::module(gpu, "depth.resolve", &shader_parts());
        let pipeline_layout = shader::pipeline_layout(gpu, "depth.resolve", &[&layout]);
        let pipeline = gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("depth.resolve"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(shader::FULLSCREEN_ENTRY),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("resolve_depth"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[],
            }),
            multiview_mask: None,
            cache: None,
        });
        graph.add_pass(Self {
            source,
            target,
            layout,
            pipeline,
            group: None,
        });
        target
    }
}

impl<W> Pass<W> for DepthResolve {
    fn name(&self) -> &'static str {
        "depth.resolve"
    }

    fn declare(&self, io: &mut PassIo) {
        io.depth(self.target, DepthLoad::Clear(0.0))
            .sample(self.source);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.group = Some(common::group(
            cx.gpu,
            "depth.resolve",
            &self.layout,
            &[Bind::View(cx.view(self.source)?)],
        ));
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &W) -> Result<(), PassError> {
        let Some(group) = &self.group else {
            return Err(cx.fail("executed before resize built its bind group"));
        };
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.fullscreen();
        Ok(())
    }
}
