pub mod memory;
mod mips;

pub use mips::{MipChain, MipGenerator};

use crate::Gpu;
use memory::{MemoryCategory, TrackedTexture};

pub fn full_mip_count(width: u32, height: u32) -> u32 {
    32 - width.max(height).max(1).leading_zeros()
}

pub fn mip_extent(width: u32, height: u32, mip: u32) -> (u32, u32) {
    ((width >> mip).max(1), (height >> mip).max(1))
}

pub fn texture_bytes(desc: &wgpu::TextureDescriptor<'_>) -> u64 {
    let format = desc.format;
    let block_bytes = format
        .block_copy_size(None)
        .or_else(|| format.block_copy_size(Some(wgpu::TextureAspect::DepthOnly)))
        .unwrap_or(4);
    let (block_width, block_height) = format.block_dimensions();
    let layers = u64::from(desc.size.depth_or_array_layers);
    (0..desc.mip_level_count)
        .map(|mip| {
            let (width, height) = mip_extent(desc.size.width, desc.size.height, mip);
            let blocks =
                u64::from(width.div_ceil(block_width)) * u64::from(height.div_ceil(block_height));
            blocks * u64::from(block_bytes)
        })
        .sum::<u64>()
        * layers
        * u64::from(desc.sample_count)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureSpec<'a> {
    pub label: &'a str,
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
    pub mip_levels: u32,
    pub usage: wgpu::TextureUsages,
}

#[derive(Debug)]
pub struct GpuTexture {
    pub texture: TrackedTexture,
    pub view: wgpu::TextureView,
}

impl GpuTexture {
    pub fn new(gpu: &Gpu, spec: &TextureSpec<'_>, category: MemoryCategory) -> Self {
        let texture = gpu.texture(
            &wgpu::TextureDescriptor {
                label: Some(spec.label),
                size: wgpu::Extent3d {
                    width: spec.width,
                    height: spec.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: spec.mip_levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: spec.format,
                usage: spec.usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            category,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self { texture, view }
    }

    pub fn solid(gpu: &Gpu, label: &str, format: wgpu::TextureFormat, rgba: [u8; 4]) -> Self {
        let texture = Self::new(
            gpu,
            &TextureSpec {
                label,
                width: 1,
                height: 1,
                format,
                mip_levels: 1,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            },
            MemoryCategory::Textures,
        );
        texture.write_rgba8(gpu, &rgba, 1, 1);
        texture
    }

    fn write_rgba8(&self, gpu: &Gpu, pixels: &[u8], width: u32, height: u32) {
        gpu.queue.write_texture(
            self.texture.as_image_copy(),
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mip_counts_cover_the_largest_side() {
        assert_eq!(full_mip_count(1, 1), 1);
        assert_eq!(full_mip_count(256, 1), 9);
        assert_eq!(full_mip_count(1920, 1080), 11);
    }

    #[test]
    fn texture_bytes_sum_mips_and_samples() {
        let desc = wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 3,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        };
        assert_eq!(texture_bytes(&desc), (16 + 4 + 1) * 4);
        let msaa_depth = wgpu::TextureDescriptor {
            format: wgpu::TextureFormat::Depth32Float,
            mip_level_count: 1,
            sample_count: 4,
            ..desc
        };
        assert_eq!(texture_bytes(&msaa_depth), 16 * 4 * 4);
        let bc = wgpu::TextureDescriptor {
            format: wgpu::TextureFormat::Bc7RgbaUnorm,
            mip_level_count: 1,
            ..desc
        };
        assert_eq!(texture_bytes(&bc), 16);
    }
}
