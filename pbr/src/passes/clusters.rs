use zenith_core::graph::{Pass, PassCx, PassError, PassIo};
use zenith_core::pipeline::ComputePipeline;
use zenith_core::{Gpu, shader, wgpu};

use crate::clusters::{CLUSTERS, words_for};
use crate::layouts::entry;
use crate::scene::{PbrScene, PbrWorld};
use crate::shaders::CLUSTER_PARTS;

const WORKGROUP: u32 = 64;

#[derive(Debug)]
pub struct ClusterPass {
    pipeline: ComputePipeline,
    group: wgpu::BindGroup,
    invocations: u32,
}

impl ClusterPass {
    pub fn new(gpu: &Gpu, scene: &PbrScene) -> Self {
        let compute = wgpu::ShaderStages::COMPUTE;
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("pbr.clusters"),
                entries: &[
                    shader::uniform_entry(0, compute),
                    shader::storage_entry(1, compute, true),
                    shader::storage_entry(2, compute, false),
                ],
            });
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pbr.clusters"),
            layout: &layout,
            entries: &[
                entry(0, scene.shading_buffer.as_entire_binding()),
                entry(1, scene.light_buffer.as_entire_binding()),
                entry(2, scene.cluster_masks.as_entire_binding()),
            ],
        });
        let pipeline_layout = shader::pipeline_layout(gpu, "pbr.clusters", &[&layout]);
        let module = shader::module(gpu, "pbr.clusters", &CLUSTER_PARTS);
        let pipeline = gpu.compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("pbr.clusters"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("build_clusters"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        Self {
            pipeline,
            group,
            invocations: CLUSTERS * words_for(scene.config().max_lights),
        }
    }
}

impl<W: PbrWorld> Pass<W> for ClusterPass {
    fn name(&self) -> &'static str {
        "pbr.clusters"
    }

    fn declare(&self, io: &mut PassIo) {
        io.compute();
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &W) -> Result<(), PassError> {
        let pass = cx.compute()?;
        pass.set_pipeline(self.pipeline.get()?);
        pass.set_bind_group(1, &self.group, &[]);
        pass.dispatch_workgroups(self.invocations.div_ceil(WORKGROUP), 1, 1);
        Ok(())
    }
}
