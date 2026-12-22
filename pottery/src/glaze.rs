use zenith_core::glam::Vec2;
use zenith_core::pipeline::StillCompiling;
use zenith_core::texture::memory::{MemoryCategory, TrackedTexture};
use zenith_core::texture::{MipGenerator, full_mip_count};
use zenith_core::{Gpu, wgpu};
use zenith_pbr::pack::{pack_unorm4, srgb_encode};

const SIZE: u32 = 1024;
const SPECKS: u32 = 2600;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

struct Chance(u32);

impl Chance {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let word = ((self.0 >> ((self.0 >> 28) + 4)) ^ self.0).wrapping_mul(277_803_737);
        ((word >> 22) ^ word) as f32 / u32::MAX as f32
    }
}

#[derive(Debug)]
pub struct Speckle {
    pub view: wgpu::TextureView,
    texture: TrackedTexture,
    mips: Option<MipGenerator>,
}

fn paint() -> Vec<u32> {
    let mut shade = vec![1.0_f32; (SIZE * SIZE) as usize];
    let mut chance = Chance(11);
    let side = SIZE as f32;
    for _ in 0..SPECKS {
        let at = Vec2::new(chance.next(), chance.next()) * side;
        let size = 0.5 + 2.6 * chance.next().powi(6);
        let strength = 0.25 + 0.6 * chance.next();
        let reach = size.ceil() as i32 + 1;
        for (dx, dy) in (-reach..=reach).flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy))) {
            let pixel = at.floor() + Vec2::new(dx as f32, dy as f32);
            let cover = (size + 0.5 - pixel.distance(at)).clamp(0.0, 1.0) * strength;
            let wrapped = pixel.rem_euclid(Vec2::splat(side)).as_uvec2();
            let index = (wrapped.y.min(SIZE - 1) * SIZE + wrapped.x.min(SIZE - 1)) as usize;
            shade[index] = shade[index].min(1.0 - cover);
        }
    }
    shade
        .into_iter()
        .map(|shade| {
            let warm = |amount: f32| srgb_encode(1.0 - (1.0 - shade) * amount);
            pack_unorm4([warm(0.86), warm(0.93), warm(1.0), 1.0])
        })
        .collect()
}

impl Speckle {
    pub fn new(gpu: &Gpu) -> Self {
        let size = wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        };
        let texture = gpu.texture(
            &wgpu::TextureDescriptor {
                label: Some("pottery.speckle"),
                size,
                mip_level_count: full_mip_count(SIZE, SIZE),
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            MemoryCategory::Textures,
        );
        let texels: Vec<u8> = paint().into_iter().flat_map(u32::to_le_bytes).collect();
        gpu.queue.write_texture(
            texture.as_image_copy(),
            &texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIZE * 4),
                rows_per_image: Some(SIZE),
            },
            size,
        );
        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
            mips: Some(MipGenerator::new(gpu, FORMAT)),
        }
    }

    pub fn finish(&mut self, gpu: &Gpu) -> Result<(), StillCompiling> {
        if let Some(mips) = &self.mips {
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            mips.generate(gpu, &mut encoder, &self.texture)?;
            gpu.queue.submit([encoder.finish()]);
            self.mips = None;
        }
        Ok(())
    }
}
