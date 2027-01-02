use zenith_core::graph::{Pass, PassCx, PassError, PassIo};
use zenith_core::pipeline::ComputePipeline;
use zenith_core::{Gpu, shader, wgpu};

use crate::layouts::entry;
use crate::scene::{PbrScene, PbrWorld};
use crate::shaders::{BEND_PARTS, with_program};

const WORKGROUP: u32 = 64;

#[derive(Debug)]
pub struct BendPass {
    layout: wgpu::BindGroupLayout,
    pipelines: Vec<ComputePipeline>,
    groups: Vec<wgpu::BindGroup>,
}

impl BendPass {
    pub fn new(gpu: &Gpu, scene: &PbrScene) -> Self {
        let compute = wgpu::ShaderStages::COMPUTE;
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("pbr.bend"),
                entries: &[
                    shader::storage_entry(0, compute, false),
                    shader::storage_entry(1, compute, false),
                    shader::uniform_entry(2, compute),
                ],
            });
        let pipeline_layout = shader::pipeline_layout(gpu, "pbr.bend", &[&layout]);
        let pipelines = scene
            .bend_programs
            .iter()
            .map(|program| {
                gpu.compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("pbr.bend"),
                    layout: Some(&pipeline_layout),
                    module: &shader::module(gpu, "pbr.bend", &with_program(&BEND_PARTS, program)),
                    entry_point: Some("bend_vertices"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                })
            })
            .collect();
        Self {
            layout,
            pipelines,
            groups: Vec::new(),
        }
    }
}

impl<W: PbrWorld> Pass<W> for BendPass {
    fn name(&self) -> &'static str {
        "pbr.bend"
    }

    fn declare(&self, io: &mut PassIo) {
        io.compute();
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let scene = world.pbr();
        for bent in &scene.bends[self.groups.len()..] {
            self.groups
                .push(cx.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("pbr.bend"),
                    layout: &self.layout,
                    entries: &[
                        entry(0, scene.geometry.vertices.as_entire_binding()),
                        entry(1, scene.skins.previous_buffer.as_entire_binding()),
                        entry(2, bent.uniform.as_entire_binding()),
                    ],
                }));
        }
        let pass = cx.compute()?;
        for (bent, group) in scene.bends.iter().zip(&self.groups) {
            pass.set_pipeline(self.pipelines[bent.program as usize].get()?);
            pass.set_bind_group(1, group, &[]);
            pass.dispatch_workgroups(bent.vertices.div_ceil(WORKGROUP), 1, 1);
        }
        Ok(())
    }
}
