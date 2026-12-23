use zenith_core::Gpu;
use zenith_core::texture::memory::MemoryCategory;
use zenith_core::texture::{GpuTexture, TextureSpec};
use zenith_core::wgpu;

pub(crate) const GRAIN: &str = include_str!("grain.wgsl");
pub(crate) const GRAIN_BINDING: u32 = 5;

const SIDE: u32 = 256;

fn pcg(seed: u32) -> u32 {
    let state = seed.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

fn triangular(hash: u32) -> i8 {
    let sum = (hash & 0xffff) as f32 + (hash >> 16) as f32;
    ((sum / 65_535.0 - 1.0) * 127.0).round() as i8
}

fn texels() -> Vec<i8> {
    (0..SIDE * SIDE)
        .map(|index| triangular(pcg(index)))
        .collect()
}

pub(crate) fn lattice(gpu: &Gpu) -> GpuTexture {
    let texture = GpuTexture::new(
        gpu,
        &TextureSpec {
            label: "post.grain",
            width: SIDE,
            height: SIDE,
            format: wgpu::TextureFormat::R8Snorm,
            mip_levels: 1,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        },
        MemoryCategory::Textures,
    );
    gpu.queue.write_texture(
        texture.texture.as_image_copy(),
        bytemuck::cast_slice(&texels()),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SIDE),
            rows_per_image: Some(SIDE),
        },
        wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        },
    );
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lattice_is_even_noise_with_a_triangular_spread() {
        let texels = texels();
        let count = texels.len() as f32;
        let unit = |texel: &i8| f32::from(*texel) / 127.0;
        let mean = texels.iter().map(unit).sum::<f32>() / count;
        let spread = texels.iter().map(|texel| unit(texel).powi(2)).sum::<f32>() / count;
        assert!(mean.abs() < 0.005, "{mean}");
        assert!((spread - 1.0 / 6.0).abs() < 0.005, "{spread}");
        for step in [1, SIDE as usize] {
            let pairs = texels.iter().zip(&texels[step..]);
            let alike = pairs.map(|(a, b)| unit(a) * unit(b)).sum::<f32>() / count;
            assert!(alike.abs() < 0.005, "{alike}");
        }
    }
}
