use zenith_core::camera::DEPTH_CLEAR;
use zenith_core::graph::{ColorLoad, DepthLoad, Pass, PassCx, PassError, PassIo};
use zenith_core::{Gpu, shader, wgpu};

use super::{
    ALBEDO_FORMAT, Features, MeshPipelineSpec, MeshPipelines, NORMALS_FORMAT, PbrTargets,
    VELOCITY_FORMAT, draw_batches,
};
use crate::scene::{CAMERA_VIEW, Layer, PbrScene, PbrWorld};
use crate::shaders::PREPASS_PARTS;

#[derive(Debug)]
pub struct PrepassPass {
    targets: PbrTargets,
    pipelines: MeshPipelines,
}

impl PrepassPass {
    pub fn new(gpu: &Gpu, scene: &PbrScene, targets: PbrTargets) -> Self {
        let layouts = &scene.layouts;
        let layout =
            shader::pipeline_layout(gpu, "pbr.prepass", &[&layouts.geometry, &layouts.material]);
        let color: Vec<_> = [NORMALS_FORMAT, VELOCITY_FORMAT]
            .into_iter()
            .chain(targets.albedo.map(|_| ALBEDO_FORMAT))
            .map(|format| {
                Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })
            })
            .collect();
        Self {
            targets,
            pipelines: MeshPipelines::new(
                gpu,
                scene,
                &PREPASS_PARTS,
                MeshPipelineSpec {
                    label: "pbr.prepass",
                    layout,
                    vertex: "vs_prepass",
                    fragment: "fs_prepass",
                    targets: color,
                    depth: shader::reverse_z_depth(true),
                    lit: false,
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
        if let Some(albedo) = self.targets.albedo {
            io.color(albedo, ColorLoad::Clear(wgpu::Color::WHITE));
        }
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let scene = world.pbr();
        self.pipelines.ready(cx.gpu, scene, Features::default());
        let pipeline = |look| self.pipelines.get(look, Features::default());
        let raster = cx.raster()?;
        raster.set_bind_group(1, &scene.geometry_group, &[]);
        draw_batches(
            raster,
            scene,
            CAMERA_VIEW,
            Layer::Solid,
            pipeline,
            "pbr.prepass",
        )
    }
}
