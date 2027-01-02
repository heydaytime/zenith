use zenith_core::camera::{DEPTH_CLEAR, DEPTH_FORMAT};
use zenith_core::graph::{Pass, PassCx, PassError, PassIo};
use zenith_core::{Gpu, shader, wgpu};

use super::{MeshPipelineSpec, ProgramPipelines, draw_batches, plain, program_pipelines};
use crate::cascades::CASCADES;
use crate::scene::{PbrScene, PbrWorld};
use crate::shaders::SHADOW_PARTS;

pub const SHADOW_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: -2,
    slope_scale: -2.5,
    clamp: 0.0,
};

#[derive(Debug)]
pub struct ShadowPass {
    pipelines: ProgramPipelines,
}

impl ShadowPass {
    pub fn new(gpu: &Gpu, scene: &PbrScene) -> Self {
        let layouts = &scene.layouts;
        let layout = shader::pipeline_layout(
            gpu,
            "pbr.shadow",
            &[&layouts.geometry, &layouts.material, &layouts.cascade],
        );
        Self {
            pipelines: program_pipelines(
                gpu,
                scene,
                &SHADOW_PARTS,
                &MeshPipelineSpec {
                    label: "pbr.shadow",
                    layout: &layout,
                    vertex: "vs_shadow",
                    fragment: Some("fs_shadow"),
                    targets: &[],
                    depth: wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::Greater),
                        stencil: wgpu::StencilState::default(),
                        bias: SHADOW_BIAS,
                    },
                },
            ),
        }
    }
}

impl<W: PbrWorld> Pass<W> for ShadowPass {
    fn name(&self) -> &'static str {
        "pbr.shadows"
    }

    fn declare(&self, io: &mut PassIo) {
        io.encoder();
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let scene = world.pbr();
        if scene.traced() {
            return Ok(());
        }
        let recorder = cx.encoder()?;
        let enabled = scene.sun.shadows;
        for cascade in 0..CASCADES {
            let mut raster = recorder.render_pass(
                "pbr.shadow_cascade",
                &[],
                Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &scene.shadow.layer_views[cascade],
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(DEPTH_CLEAR),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
            );
            if enabled {
                raster.set_bind_group(1, &scene.geometry_group, &[]);
                raster.set_bind_group(3, &scene.shadow.cascade_groups[cascade], &[]);
                draw_batches(
                    &mut raster,
                    scene,
                    1 + cascade,
                    plain(&self.pipelines),
                    "pbr.shadows",
                )?;
            }
        }
        Ok(())
    }
}
