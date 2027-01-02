use zenith_core::graph::{Pass, PassCx, PassError, PassIo};
use zenith_core::pipeline::ComputePipeline;
use zenith_core::{Gpu, shader, wgpu};

use crate::layouts::entry;
use crate::scene::{Morphed, PbrWorld};
use crate::shaders::MORPH_PARTS;

const WORKGROUP: u32 = 64;

#[derive(Debug)]
pub struct MorphPass {
    layout: wgpu::BindGroupLayout,
    pipeline: ComputePipeline,
    groups: Vec<wgpu::BindGroup>,
}

impl MorphPass {
    pub fn new(gpu: &Gpu) -> Self {
        let compute = wgpu::ShaderStages::COMPUTE;
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("pbr.morph"),
                entries: &[
                    shader::storage_entry(0, compute, false),
                    shader::storage_entry(1, compute, false),
                    shader::storage_entry(2, compute, true),
                    shader::storage_entry(3, compute, true),
                    shader::storage_entry(4, compute, true),
                    shader::uniform_entry(5, compute),
                ],
            });
        let pipeline_layout = shader::pipeline_layout(gpu, "pbr.morph", &[&layout]);
        let pipeline = gpu.compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("pbr.morph"),
            layout: Some(&pipeline_layout),
            module: &shader::module(gpu, "pbr.morph", &MORPH_PARTS),
            entry_point: Some("morph"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        Self {
            layout,
            pipeline,
            groups: Vec::new(),
        }
    }
}

impl<W: PbrWorld> Pass<W> for MorphPass {
    fn name(&self) -> &'static str {
        "pbr.morph"
    }

    fn declare(&self, io: &mut PassIo) {
        io.encoder();
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let scene = world.pbr();
        let morphs = &scene.morphs;
        for morphed in &morphs.meshes[self.groups.len()..] {
            let source = morphs.source(morphed);
            self.groups
                .push(cx.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("pbr.morph"),
                    layout: &self.layout,
                    entries: &[
                        entry(0, scene.geometry.vertices.as_entire_binding()),
                        entry(1, scene.skins.previous_buffer.as_entire_binding()),
                        entry(2, source.starts.as_entire_binding()),
                        entry(3, source.deltas.as_entire_binding()),
                        entry(4, morphed.weights.as_entire_binding()),
                        entry(5, morphed.uniform.as_entire_binding()),
                    ],
                }));
        }
        if !morphs.meshes.iter().any(Morphed::moving) {
            return Ok(());
        }
        let pipeline = self.pipeline.get()?;
        let recorder = cx.encoder()?;
        let mut pass = recorder.compute_pass("pbr.morph");
        pass.set_pipeline(pipeline);
        for (morphed, group) in morphs.meshes.iter().zip(&self.groups) {
            if morphed.moving() {
                pass.set_bind_group(1, group, &[]);
                pass.dispatch_workgroups(morphed.vertices.div_ceil(WORKGROUP), 1, 1);
            }
        }
        Ok(())
    }
}
