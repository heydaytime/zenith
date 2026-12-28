use zenith_core::pipeline::{RenderPipeline, StillCompiling};
use zenith_core::texture::MipGenerator;
use zenith_core::texture::full_mip_count;
use zenith_core::texture::memory::{MemoryCategory, TrackedTexture};
use zenith_core::{Gpu, shader, wgpu};

pub const FLOOR_SOURCE: &str = include_str!("floor.wgsl");
pub const FLOOR_PARTS: [&str; 4] = [
    shader::FULLSCREEN,
    shader::MATH,
    shader::COLOR,
    FLOOR_SOURCE,
];

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct FloorParams {
    size: f32,
    span: f32,
    tiles: f32,
    puddles: f32,
    seed: u32,
    pad: [u32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloorLook {
    pub size: u32,
    pub span: f32,
    pub tiles: u32,
    pub puddles: f32,
    pub seed: u32,
}

impl Default for FloorLook {
    fn default() -> Self {
        Self {
            size: 1024,
            span: 12.0,
            tiles: 8,
            puddles: 0.42,
            seed: 7,
        }
    }
}

#[derive(Debug)]
pub struct FloorTextures {
    pub base_color: wgpu::TextureView,
    pub surface: wgpu::TextureView,
    pub normal: wgpu::TextureView,
    textures: [TrackedTexture; 3],
    bake: Option<Bake>,
}

#[derive(Debug)]
struct Bake {
    group: wgpu::BindGroup,
    pipeline: RenderPipeline,
    mips: [MipGenerator; 3],
}

const FORMATS: [wgpu::TextureFormat; 3] = [
    wgpu::TextureFormat::Rgba8UnormSrgb,
    wgpu::TextureFormat::Rgba8Unorm,
    wgpu::TextureFormat::Rgba16Float,
];

impl FloorTextures {
    pub fn new(gpu: &Gpu, look: &FloorLook) -> Self {
        let textures = FORMATS.map(|format| {
            gpu.texture(
                &wgpu::TextureDescriptor {
                    label: Some("forge.floor"),
                    size: wgpu::Extent3d {
                        width: look.size,
                        height: look.size,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: full_mip_count(look.size, look.size),
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                },
                MemoryCategory::Textures,
            )
        });
        let params = gpu.buffer_init(
            "forge.floor",
            bytemuck::bytes_of(&FloorParams {
                size: look.size as f32,
                span: look.span,
                tiles: look.tiles as f32,
                puddles: look.puddles,
                seed: look.seed,
                pad: [0; 3],
            }),
            wgpu::BufferUsages::UNIFORM,
            MemoryCategory::Buffers,
        );
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("forge.floor"),
                entries: &[shader::uniform_entry(0, wgpu::ShaderStages::FRAGMENT)],
            });
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("forge.floor"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: params.as_entire_binding(),
            }],
        });
        let pipeline_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("forge.floor"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
        let module = shader::module(gpu, "forge.floor", &FLOOR_PARTS);
        let targets = FORMATS.map(|format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        });
        let pipeline = gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("forge.floor"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(shader::FULLSCREEN_ENTRY),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_floor"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        let [base_color, surface, normal] = textures
            .each_ref()
            .map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()));
        Self {
            base_color,
            surface,
            normal,
            textures,
            bake: Some(Bake {
                group,
                pipeline,
                mips: FORMATS.map(|format| MipGenerator::new(gpu, format)),
            }),
        }
    }

    pub fn bake(&mut self, gpu: &Gpu) -> Result<(), StillCompiling> {
        let Some(bake) = &self.bake else {
            return Ok(());
        };
        let top = self.textures.each_ref().map(|texture| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("forge.floor.top"),
                mip_level_count: Some(1),
                ..Default::default()
            })
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("forge.floor"),
            });
        {
            let attachments = top.each_ref().map(|view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("forge.floor"),
                color_attachments: &attachments,
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(bake.pipeline.get()?);
            pass.set_bind_group(0, &bake.group, &[]);
            pass.draw(0..3, 0..1);
        }
        for (mips, texture) in bake.mips.iter().zip(&self.textures) {
            mips.generate(gpu, &mut encoder, texture)?;
        }
        gpu.queue.submit([encoder.finish()]);
        self.bake = None;
        Ok(())
    }
}
