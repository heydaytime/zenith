use crate::Gpu;
use crate::pipeline::{RenderPipeline, StillCompiling};
use crate::shader;

const SOURCE: &str = "
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;

@fragment
fn downsample(in: FullscreenOut) -> @location(0) vec4f {
    return textureSampleLevel(source, source_sampler, in.uv, 0.0);
}
";

#[derive(Debug)]
pub struct MipGenerator {
    layout: wgpu::BindGroupLayout,
    pipeline: RenderPipeline,
}

impl MipGenerator {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Self {
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("zenith.mips"),
                entries: &[
                    shader::texture_entry(0, wgpu::ShaderStages::FRAGMENT),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let pipeline_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("zenith.mips"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
        let module = shader::module(gpu, "zenith.mips", &[shader::FULLSCREEN, SOURCE]);
        let pipeline = shader::fullscreen_pipeline(
            gpu,
            &shader::FullscreenPipeline {
                label: "zenith.mips",
                layout: &pipeline_layout,
                module: &module,
                fragment_entry: "downsample",
                formats: &[format],
                blend: None,
            },
        );
        Self { layout, pipeline }
    }

    pub fn chain(&self, gpu: &Gpu, texture: &wgpu::Texture) -> MipChain {
        let mip_view = |mip| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("zenith.mips"),
                base_mip_level: mip,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let levels = (1..texture.mip_level_count())
            .map(|mip| {
                let source = mip_view(mip - 1);
                let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("zenith.mips"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&source),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&gpu.samplers.linear_clamp),
                        },
                    ],
                });
                (mip_view(mip), bind_group)
            })
            .collect();
        MipChain {
            pipeline: self.pipeline.clone(),
            levels,
        }
    }

    pub fn generate(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
    ) -> Result<(), StillCompiling> {
        self.chain(gpu, texture).encode(encoder)
    }
}

#[derive(Debug)]
pub struct MipChain {
    pipeline: RenderPipeline,
    levels: Vec<(wgpu::TextureView, wgpu::BindGroup)>,
}

impl MipChain {
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder) -> Result<(), StillCompiling> {
        let pipeline = self.pipeline.get()?;
        for (destination, source) in &self.levels {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("zenith.mips"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: destination,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, source, &[]);
            pass.draw(0..3, 0..1);
        }
        Ok(())
    }
}
