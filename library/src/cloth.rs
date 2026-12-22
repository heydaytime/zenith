use zenith_core::pipeline::{RenderPipeline, StillCompiling};
use zenith_core::texture::memory::{MemoryCategory, TrackedTexture};
use zenith_core::texture::{MipGenerator, full_mip_count};
use zenith_core::{Gpu, shader, wgpu};

use crate::row::MATERIALS;

const SIZE: u32 = 512;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub const PARTS: [&str; 2] = [shader::MATH, include_str!("shaders/cloth.wgsl")];

#[derive(Debug)]
pub struct Cloths {
    textures: Vec<TrackedTexture>,
    pub views: Vec<wgpu::TextureView>,
    pipeline: RenderPipeline,
    mips: MipGenerator,
}

impl Cloths {
    pub fn new(gpu: &Gpu) -> Self {
        let textures: Vec<TrackedTexture> = (0..MATERIALS)
            .map(|_| {
                gpu.texture(
                    &wgpu::TextureDescriptor {
                        label: Some("library.cloth"),
                        size: wgpu::Extent3d {
                            width: SIZE,
                            height: SIZE,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: full_mip_count(SIZE, SIZE),
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: FORMAT,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    },
                    MemoryCategory::Textures,
                )
            })
            .collect();
        let module = shader::module(gpu, "library.cloth", &PARTS);
        let layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("library.cloth"),
                bind_group_layouts: &[],
                immediate_size: 0,
            });
        Self {
            views: textures
                .iter()
                .map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()))
                .collect(),
            textures,
            pipeline: shader::mesh_pipeline(
                gpu,
                &shader::MeshPipeline {
                    label: "library.cloth",
                    layout: &layout,
                    module: &module,
                    vertex_entry: "vs_cloth",
                    fragment_entry: "fs_cloth",
                    buffers: &[],
                    format: FORMAT,
                    samples: 1,
                    depth: None,
                    cull: None,
                    blend: None,
                },
            ),
            mips: MipGenerator::new(gpu, FORMAT),
        }
    }

    pub fn weave(&self, gpu: &Gpu) -> Result<(), StillCompiling> {
        let pipeline = self.pipeline.get()?;
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("library.cloth"),
            });
        for (kind, texture) in (0u32..).zip(&self.textures) {
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                mip_level_count: Some(1),
                ..Default::default()
            });
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("library.cloth"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(pipeline);
                pass.draw(0..3, kind..kind + 1);
            }
            self.mips.generate(gpu, &mut encoder, texture)?;
        }
        gpu.queue.submit([encoder.finish()]);
        Ok(())
    }
}
