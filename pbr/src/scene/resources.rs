use zenith_core::camera::DEPTH_FORMAT;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer, TrackedTexture};
use zenith_core::{Gpu, wgpu};

use super::CASCADE_STRIDE;
use crate::cascades::CASCADES;
use crate::layouts::PbrLayouts;

#[derive(Debug)]
pub(crate) struct ShadowResources {
    _texture: TrackedTexture,
    pub(crate) array_view: wgpu::TextureView,
    pub(crate) layer_views: [wgpu::TextureView; CASCADES],
    pub(crate) sampler: wgpu::Sampler,
    pub(crate) cascade_buffer: TrackedBuffer,
    pub(crate) cascade_groups: [wgpu::BindGroup; CASCADES],
}

impl ShadowResources {
    pub(crate) fn new(gpu: &Gpu, layouts: &PbrLayouts, size: u32) -> Self {
        let texture = gpu.texture(
            &wgpu::TextureDescriptor {
                label: Some("pbr.shadow_map"),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: CASCADES as u32,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            MemoryCategory::RenderTargets,
        );
        let array_view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("pbr.shadow_map"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layer_views = std::array::from_fn(|layer| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("pbr.shadow_cascade"),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer as u32,
                array_layer_count: Some(1),
                ..Default::default()
            })
        });
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("pbr.shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::GreaterEqual),
            ..Default::default()
        });
        let cascade_buffer = gpu.buffer(
            "pbr.cascades",
            CASCADE_STRIDE * CASCADES as u64,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            MemoryCategory::Buffers,
        );
        let cascade_groups = std::array::from_fn(|index| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("pbr.cascade"),
                layout: &layouts.cascade,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &cascade_buffer,
                        offset: index as u64 * CASCADE_STRIDE,
                        size: wgpu::BufferSize::new(64),
                    }),
                }],
            })
        });
        Self {
            _texture: texture,
            array_view,
            layer_views,
            sampler,
            cascade_buffer,
            cascade_groups,
        }
    }
}
