use std::collections::HashMap;

use zenith_core::camera::DEPTH_FORMAT;
use zenith_core::graph::{ColorLoad, Pass, PassCx, PassError, PassIo, ResizeCx, TargetId};
use zenith_core::pipeline::{RenderPipeline, StillCompiling};
use zenith_core::{Gpu, shader, wgpu};

use super::{Features, MeshPipelineSpec, PbrTargets, draw_batches, program_modules, switch};
use crate::material::Variant;
use crate::scene::{CAMERA_VIEW, LightingBindings, MaterialLook, PbrScene, PbrWorld};
#[cfg(not(target_arch = "wasm32"))]
use crate::shaders::{BOUNCE, UNBOUNCED, traced_parts};
use crate::shaders::{FORWARD_PARTS, NO_PROGRAM, with_program};

#[derive(Debug)]
struct ForwardPipelines {
    layout: wgpu::PipelineLayout,
    modules: Vec<wgpu::ShaderModule>,
    color: wgpu::ColorTargetState,
    made: HashMap<(MaterialLook, Features), RenderPipeline>,
}

impl ForwardPipelines {
    fn new(
        gpu: &Gpu,
        scene: &PbrScene,
        layout: wgpu::PipelineLayout,
        parts: &[&str],
        color: wgpu::ColorTargetState,
    ) -> Self {
        let mut pipelines = Self {
            layout,
            modules: program_modules(gpu, scene, "pbr.forward", parts),
            color,
            made: HashMap::new(),
        };
        for program in 0..pipelines.modules.len() {
            for variant in Variant::ALL {
                let look = MaterialLook {
                    program,
                    coated: program > 0,
                    variant,
                };
                pipelines.make(gpu, look, Features::default());
            }
        }
        pipelines
    }

    fn make(&mut self, gpu: &Gpu, look: MaterialLook, features: Features) {
        let [lamps, glass] = features.constants();
        let Self {
            layout,
            modules,
            color,
            made,
        } = self;
        made.entry((look, features)).or_insert_with(|| {
            MeshPipelineSpec {
                label: "pbr.forward",
                layout,
                vertex: "vs_mesh",
                fragment: Some("fs_forward"),
                targets: &[Some(color.clone())],
                depth: depth_equal_or_nearer(),
            }
            .pipeline(
                gpu,
                &modules[look.program],
                look.variant,
                &[switch("COATED", look.coated), lamps, glass],
            )
        });
    }

    fn get(
        &self,
        look: MaterialLook,
        features: Features,
    ) -> Result<&wgpu::RenderPipeline, StillCompiling> {
        self.made[&(look, features)].get().or_else(|_| {
            let simplest = MaterialLook {
                coated: look.program > 0,
                ..look
            };
            self.made[&(simplest, Features::default())].get()
        })
    }
}

#[derive(Debug)]
pub struct ForwardPass {
    targets: PbrTargets,
    pipelines: ForwardPipelines,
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
) -> (Vec<&'static str>, Option<&wgpu::BindGroupLayout>) {
    match &scene.rays {
        Some(rays) => {
            let bounce = if bounced { BOUNCE } else { UNBOUNCED };
            (traced_parts(bounce).to_vec(), Some(&rays.layout))
        }
        None => (FORWARD_PARTS.to_vec(), None),
    }
}

#[cfg(target_arch = "wasm32")]
fn lighting_path(_: &PbrScene, _: bool) -> (Vec<&'static str>, Option<&wgpu::BindGroupLayout>) {
    (FORWARD_PARTS.to_vec(), None)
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
            pipelines: ForwardPipelines::new(gpu, scene, layout, &parts, color),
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
        for material in &scene.materials {
            self.pipelines.make(cx.gpu, material.look(), features);
        }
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
        draw_batches(raster, scene, CAMERA_VIEW, pipeline, "pbr.forward")?;
        raster.set_pipeline(self.sky.get()?);
        raster.fullscreen();
        Ok(())
    }
}
