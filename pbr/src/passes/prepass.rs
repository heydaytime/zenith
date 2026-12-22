use zenith_core::camera::DEPTH_CLEAR;
use zenith_core::graph::{ColorLoad, DepthLoad, Pass, PassCx, PassError, PassIo};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::{Gpu, shader, wgpu};

use super::{
    MeshPipelineSpec, NORMALS_FORMAT, PbrTargets, VELOCITY_FORMAT, draw_batches, variant_pipelines,
};
use crate::scene::{CAMERA_VIEW, PbrScene, PbrWorld};
use crate::shaders::PREPASS_PARTS;

#[derive(Debug)]
pub struct PrepassPass {
    targets: PbrTargets,
    pipelines: [RenderPipeline; 4],
}

impl PrepassPass {
    pub fn new(gpu: &Gpu, scene: &PbrScene, targets: PbrTargets) -> Self {
        let layouts = &scene.layouts;
        let layout =
            shader::pipeline_layout(gpu, "pbr.prepass", &[&layouts.geometry, &layouts.material]);
        let module = shader::module(gpu, "pbr.prepass", &PREPASS_PARTS);
        let color = [NORMALS_FORMAT, VELOCITY_FORMAT].map(|format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        });
        Self {
            targets,
            pipelines: variant_pipelines(
                gpu,
                &MeshPipelineSpec {
                    label: "pbr.prepass",
                    layout: &layout,
                    module: &module,
                    vertex: "vs_prepass",
                    fragment: Some("fs_prepass"),
                    targets: &color,
                    depth: shader::reverse_z_depth(true),
                },
            ),
        }
    }
}

impl<W: PbrWorld> Pass<W> for PrepassPass {
    fn name(&self) -> &'static str {
        "pbr.prepass"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(
            self.targets.view_normals_roughness,
            ColorLoad::Clear(wgpu::Color::TRANSPARENT),
        )
        .color(
            self.targets.velocity,
            ColorLoad::Clear(wgpu::Color::TRANSPARENT),
        )
        .depth(self.targets.depth, DepthLoad::Clear(DEPTH_CLEAR));
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let scene = world.pbr();
        let raster = cx.raster()?;
        raster.set_bind_group(1, &scene.geometry_group, &[]);
        draw_batches(raster, scene, CAMERA_VIEW, &self.pipelines, "pbr.prepass")
    }
}
