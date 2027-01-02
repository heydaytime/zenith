use zenith_core::glam::{Mat3, Quat, Vec3};
use zenith_core::texture::memory::{MemoryCategory, TrackedTexture};
use zenith_core::{Gpu, wgpu};

pub const MAX_LAMPS: usize = 64;
pub const FIT_SIZE: usize = 32;

const FIT: &[u8; FIT_SIZE * FIT_SIZE * 8] = include_bytes!("lamps.bin");

const RECT: u32 = 0;
const DISC: u32 = 1;
const SPOT: u32 = 2;
const TWO_SIDED: u32 = 1 << 8;
const SHADOWS: u32 = 1 << 9;
const MATTE: u32 = 1 << 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LampShape {
    Rect { width: f32, height: f32 },
    Disc { radius: f32 },
    Spot { radius: f32, inner: f32, outer: f32 },
    Ball { radius: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub shape: LampShape,
    pub position: Vec3,
    pub rotation: Quat,
    pub light: Vec3,
    pub reach: f32,
    pub two_sided: bool,
    pub shadows: bool,
    pub highlights: bool,
}

impl Lamp {
    pub fn new(shape: LampShape, position: Vec3, toward: Vec3, light: Vec3) -> Self {
        Self {
            shape,
            position,
            rotation: aimed(toward),
            light,
            reach: 0.0,
            two_sided: false,
            shadows: true,
            highlights: true,
        }
    }

    pub(crate) fn gpu(&self) -> GpuLamp {
        let (kind, half, cone) = match self.shape {
            LampShape::Rect { width, height } => (RECT, [0.5 * width, 0.5 * height], [0.0; 2]),
            LampShape::Disc { radius } => (DISC, [radius; 2], [0.0; 2]),
            LampShape::Spot {
                radius,
                inner,
                outer,
            } => {
                let (inner, outer) = (inner.min(outer).cos(), outer.cos());
                let scale = (inner - outer).max(1e-4).recip();
                (SPOT, [radius; 2], [scale, -outer * scale])
            }
            LampShape::Ball { radius } => (SPOT, [radius; 2], [0.0, 1.0]),
        };
        let flag = |on: bool, bit: u32| if on { bit } else { 0 };
        GpuLamp {
            center: self.position.to_array(),
            kind: kind
                | flag(self.two_sided, TWO_SIDED)
                | flag(self.shadows, SHADOWS)
                | flag(!self.highlights, MATTE),
            across: (self.rotation * Vec3::X).to_array(),
            half_width: half[0],
            up: (self.rotation * Vec3::Y).to_array(),
            half_height: half[1],
            light: self.light.to_array(),
            reach: self.reach,
            cone,
            pad: [0.0; 2],
        }
    }
}

fn aimed(toward: Vec3) -> Quat {
    let ahead = toward.try_normalize().unwrap_or(Vec3::NEG_Y);
    let level = if ahead.y.abs() > 0.999 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let back = -ahead;
    let across = level.cross(back).normalize();
    Quat::from_mat3(&Mat3::from_cols(across, back.cross(across), back))
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuLamp {
    center: [f32; 3],
    kind: u32,
    across: [f32; 3],
    half_width: f32,
    up: [f32; 3],
    half_height: f32,
    light: [f32; 3],
    reach: f32,
    cone: [f32; 2],
    pad: [f32; 2],
}

pub(crate) fn fit_texture(gpu: &Gpu) -> TrackedTexture {
    let side = FIT_SIZE as u32;
    let size = wgpu::Extent3d {
        width: side,
        height: side,
        depth_or_array_layers: 1,
    };
    let texture = gpu.texture(
        &wgpu::TextureDescriptor {
            label: Some("pbr.lamp_fit"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        MemoryCategory::Textures,
    );
    gpu.queue.write_texture(
        texture.as_image_copy(),
        FIT,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(side * 8),
            rows_per_image: Some(side),
        },
        size,
    );
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lamp_faces_where_it_is_aimed() {
        for toward in [Vec3::NEG_Y, Vec3::X, Vec3::new(1.0, -2.0, 0.5), Vec3::Y] {
            let shape = LampShape::Disc { radius: 1.0 };
            let lamp = Lamp::new(shape, Vec3::ZERO, toward, Vec3::ONE);
            let ahead = lamp.rotation * Vec3::NEG_Z;
            assert!(
                ahead.distance(toward.normalize()) < 1e-4,
                "{toward} gave {ahead}"
            );
        }
    }
}
