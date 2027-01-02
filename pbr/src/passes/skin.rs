use zenith_core::graph::{Pass, PassCx, PassError, PassIo};
use zenith_core::pipeline::ComputePipeline;
use zenith_core::{Gpu, shader, wgpu};

use crate::layouts::entry;
use crate::scene::{PbrScene, PbrWorld};
use crate::shaders::SKIN_PARTS;

const WORKGROUP: u32 = 64;

#[derive(Debug)]
pub struct SkinPass {
    pipeline: ComputePipeline,
    group: wgpu::BindGroup,
}

impl SkinPass {
    pub fn new(gpu: &Gpu, scene: &PbrScene) -> Self {
        let compute = wgpu::ShaderStages::COMPUTE;
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("pbr.skin"),
                entries: &[
                    shader::storage_entry(0, compute, false),
                    shader::storage_entry(1, compute, true),
                    shader::storage_entry(2, compute, true),
                    shader::storage_entry(3, compute, true),
                    shader::storage_entry(4, compute, false),
                    shader::uniform_entry(5, compute),
                ],
            });
        let skins = &scene.skins;
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pbr.skin"),
            layout: &layout,
            entries: &[
                entry(0, scene.geometry.vertices.as_entire_binding()),
                entry(1, skins.influence_buffer.as_entire_binding()),
                entry(2, skins.skinned_buffer.as_entire_binding()),
                entry(3, skins.joint_buffer.as_entire_binding()),
                entry(4, skins.previous_buffer.as_entire_binding()),
                entry(5, skins.count_buffer.as_entire_binding()),
            ],
        });
        let pipeline_layout = shader::pipeline_layout(gpu, "pbr.skin", &[&layout]);
        let module = shader::module(gpu, "pbr.skin", &SKIN_PARTS);
        let pipeline = gpu.compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("pbr.skin"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("skin"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        Self { pipeline, group }
    }
}

impl<W: PbrWorld> Pass<W> for SkinPass {
    fn name(&self) -> &'static str {
        "pbr.skin"
    }

    fn declare(&self, io: &mut PassIo) {
        io.encoder();
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let moving = world.pbr().skins.moving();
        if moving == 0 {
            return Ok(());
        }
        let recorder = cx.encoder()?;
        let mut pass = recorder.compute_pass("pbr.skin");
        pass.set_pipeline(self.pipeline.get()?);
        pass.set_bind_group(1, &self.group, &[]);
        pass.dispatch_workgroups(moving.div_ceil(WORKGROUP), 1, 1);
        Ok(())
    }
}
