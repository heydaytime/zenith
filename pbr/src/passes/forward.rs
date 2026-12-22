use zenith_core::camera::DEPTH_FORMAT;
use zenith_core::graph::{ColorLoad, Pass, PassCx, PassError, PassIo, ResizeCx, TargetId};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::{Gpu, shader, wgpu};

use super::{MeshPipelineSpec, PbrTargets, draw_batches, variant_pipelines};
use crate::scene::{CAMERA_VIEW, LightingBindings, PbrScene, PbrWorld};
use crate::shaders::FORWARD_PARTS;

#[derive(Debug)]
pub struct ForwardPass {
    targets: PbrTargets,
    pipelines: [RenderPipeline; 4],
    sky: RenderPipeline,
    occlusion: Option<(TargetId, LightingBindings)>,
    occluded_group: Option<wgpu::BindGroup>,
}

fn depth_equal_or_nearer() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(false),
        depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

impl ForwardPass {
    pub fn new(
        gpu: &Gpu,
        scene: &PbrScene,
        targets: PbrTargets,
        occlusion: Option<TargetId>,
    ) -> Self {
        let layouts = &scene.layouts;
        let layout = shader::pipeline_layout(
            gpu,
            "pbr.forward",
            &[&layouts.geometry, &layouts.material, &layouts.lighting],
        );
        let module = shader::module(gpu, "pbr.forward", &FORWARD_PARTS);
        let color = [Some(wgpu::ColorTargetState {
            format: gpu.hdr_format(),
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let sky_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("pbr.sky"),
                bind_group_layouts: &[
                    Some(&gpu.globals_layout),
                    None,
                    None,
                    Some(&layouts.lighting),
                ],
                immediate_size: 0,
            });
        let sky = gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("pbr.sky"),
            layout: Some(&sky_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(shader::FULLSCREEN_ENTRY),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(depth_equal_or_nearer()),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_sky"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color,
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            targets,
            pipelines: variant_pipelines(
                gpu,
                &MeshPipelineSpec {
                    label: "pbr.forward",
                    layout: &layout,
                    module: &module,
                    vertex: "vs_mesh",
                    fragment: Some("fs_forward"),
                    targets: &color,
                    depth: depth_equal_or_nearer(),
                },
            ),
            sky,
            occlusion: occlusion.map(|target| (target, scene.lighting.clone())),
            occluded_group: None,
        }
    }
}

impl<W: PbrWorld> Pass<W> for ForwardPass {
    fn name(&self) -> &'static str {
        "pbr.forward"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.targets.color, ColorLoad::Clear(wgpu::Color::BLACK))
            .depth_read_only(self.targets.depth);
        if let Some((target, _)) = &self.occlusion {
            io.sample(*target);
        }
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.occluded_group = self
            .occlusion
            .as_ref()
            .map(|(target, bindings)| bindings.group(cx.gpu, cx.targets.view(*target)));
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let scene = world.pbr();
        let raster = cx.raster()?;
        raster.set_bind_group(1, &scene.geometry_group, &[]);
        let lighting = match (&self.occlusion, &self.occluded_group) {
            (None, _) => &scene.lighting_group,
            (Some(_), Some(group)) => group,
            (Some(_), None) => {
                return Err(PassError::Failed {
                    pass: "pbr.forward",
                    message: "executed before resize bound the occlusion target".to_owned(),
                });
            }
        };
        raster.set_bind_group(3, lighting, &[]);
        draw_batches(raster, scene, CAMERA_VIEW, &self.pipelines, "pbr.forward")?;
        raster.set_pipeline(self.sky.get()?);
        raster.fullscreen();
        Ok(())
    }
}
