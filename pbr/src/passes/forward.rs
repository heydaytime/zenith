use std::borrow::Cow;

use zenith_core::camera::DEPTH_FORMAT;
use zenith_core::graph::{ColorLoad, Pass, PassCx, PassError, PassIo, Raster, ResizeCx, TargetId};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::{Gpu, shader, wgpu};

use super::{Features, MeshPipelineSpec, MeshPipelines, PbrTargets, draw_batches};
#[cfg(not(target_arch = "wasm32"))]
use crate::hits::hit_programs;
use crate::scene::{CAMERA_VIEW, Layer, LightingBindings, PbrScene, PbrWorld};
#[cfg(not(target_arch = "wasm32"))]
use crate::shaders::{BOUNCE, UNBOUNCED, traced_parts};
use crate::shaders::{FORWARD_PARTS, NO_PROGRAM, with_program};

#[derive(Debug)]
pub struct ForwardPass {
    targets: PbrTargets,
    pipelines: MeshPipelines,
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

#[cfg(not(target_arch = "wasm32"))]
fn lighting_path(
    scene: &PbrScene,
    bounced: bool,
) -> (Vec<Cow<'static, str>>, Option<&wgpu::BindGroupLayout>) {
    match &scene.rays {
        Some(rays) => {
            let bounce = if bounced { BOUNCE } else { UNBOUNCED };
            let mut parts = traced_parts(bounce).map(Cow::Borrowed).to_vec();
            parts.push(Cow::Owned(hit_programs(&scene.programs)));
            (parts, Some(&rays.layout))
        }
        None => (FORWARD_PARTS.map(Cow::Borrowed).to_vec(), None),
    }
}

#[cfg(target_arch = "wasm32")]
fn lighting_path(
    _: &PbrScene,
    _: bool,
) -> (Vec<Cow<'static, str>>, Option<&wgpu::BindGroupLayout>) {
    (FORWARD_PARTS.map(Cow::Borrowed).to_vec(), None)
}

impl ForwardPass {
    pub fn new(
        gpu: &Gpu,
        scene: &PbrScene,
        targets: PbrTargets,
        occlusion: Option<TargetId>,
        bounce: Option<TargetId>,
    ) -> Self {
        let layouts = &scene.layouts;
        let (parts, rays) = lighting_path(scene, bounce.is_some());
        let parts: Vec<&str> = parts.iter().map(Cow::as_ref).collect();
        let mut groups = vec![&layouts.geometry, &layouts.material, &layouts.lighting];
        groups.extend(rays);
        let layout = shader::pipeline_layout(gpu, "pbr.forward", &groups);
        let module = shader::module(gpu, "pbr.sky", &with_program(&FORWARD_PARTS, NO_PROGRAM));
        let color = wgpu::ColorTargetState {
            format: gpu.hdr_format(),
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        };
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
                targets: &[Some(color.clone())],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            targets,
            pipelines: MeshPipelines::new(
                gpu,
                scene,
                &parts,
                MeshPipelineSpec {
                    label: "pbr.forward",
                    layout,
                    vertex: "vs_mesh",
                    fragment: "fs_forward",
                    targets: vec![Some(color)],
                    depth: depth_equal_or_nearer(),
                    lit: true,
                },
            ),
            sky,
            occlusion: bounce
                .or(occlusion)
                .map(|target| (target, scene.lighting.clone())),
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
        let features = Features::of(scene);
        self.pipelines.ready(cx.gpu, scene, features);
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
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(group) = scene.rays.as_ref().and_then(|rays| rays.group.as_ref()) {
            raster.set_bind_group(4, group, &[]);
        }
        let pipeline = |look| self.pipelines.get(look, features);
        let draw = |raster: &mut Raster<'_>, layer| {
            draw_batches(raster, scene, CAMERA_VIEW, layer, pipeline, "pbr.forward")
        };
        draw(raster, Layer::Solid)?;
        raster.set_pipeline(self.sky.get()?);
        raster.fullscreen();
        draw(raster, Layer::Tint)?;
        draw(raster, Layer::Shine)
    }
}
