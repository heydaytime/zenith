use glam::DVec3;
use zenith_core::graph::{EncoderRecorder, PassError};
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::{Gpu, shader, wgpu};

use crate::lut::Lut;
use crate::shaders::AIR_PARTS;

pub const AIR_SIZE: (u32, u32) = (256, 128);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct AirUniform {
    distance: f32,
    sun_across: f32,
    sun_along: f32,
    cloud_radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AirFrame {
    pub distance: f64,
    pub sun_along: f64,
    pub sun_across: DVec3,
}

impl AirFrame {
    pub fn new(eye: DVec3, sun: DVec3) -> Self {
        let distance = eye.length();
        let axis = eye / distance;
        let sun_along = axis.dot(sun);
        Self {
            distance,
            sun_along,
            sun_across: sun - axis * sun_along,
        }
    }

    pub fn azimuth_axis(&self) -> DVec3 {
        self.sun_across.normalize_or_zero()
    }

    pub fn uniform(&self, cloud_radius: f32) -> AirUniform {
        AirUniform {
            distance: self.distance as f32,
            sun_across: self.sun_across.length() as f32,
            sun_along: self.sun_along as f32,
            cloud_radius,
        }
    }
}

#[derive(Debug)]
pub struct AirTable {
    table: Lut<3>,
    uniform: TrackedBuffer,
    group: wgpu::BindGroup,
    built: Option<AirUniform>,
}

impl AirTable {
    pub fn new(gpu: &Gpu, atmosphere: &wgpu::BindGroupLayout) -> Self {
        let uniform = gpu.uniform_buffer::<AirUniform>("planet.air");
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("planet.air"),
                entries: &[shader::uniform_entry(0, wgpu::ShaderStages::FRAGMENT)],
            });
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("planet.air"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            table: Lut::new(
                gpu,
                &shader::module(gpu, "planet.air", &AIR_PARTS),
                "march_air",
                &[atmosphere, &layout],
                [
                    "planet.air.near",
                    "planet.air.far",
                    "planet.air.transmittance",
                ],
                AIR_SIZE,
            ),
            uniform,
            group,
            built: None,
        }
    }

    pub fn views(&self) -> [&wgpu::TextureView; 3] {
        self.table.views()
    }

    pub fn pending(&self, air: &AirUniform) -> bool {
        self.built.as_ref() != Some(air)
    }

    pub fn build(
        &mut self,
        gpu: &Gpu,
        recorder: &mut EncoderRecorder<'_>,
        atmosphere: &wgpu::BindGroup,
        air: &AirUniform,
    ) -> Result<(), PassError> {
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(air));
        self.table.draw(recorder, &[atmosphere, &self.group])?;
        self.built = Some(*air);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spin_that_carries_the_sun_keeps_the_air_table() {
        let eye = DVec3::new(0.0, 0.0, 29_892.0);
        let sun = DVec3::new(-0.62, 0.38, 0.69).normalize();
        let still = AirFrame::new(eye, sun);
        for step in 0..360 {
            let turn = glam::DMat3::from_rotation_y(f64::from(step).to_radians())
                * glam::DMat3::from_rotation_x(0.3);
            let turned = AirFrame::new(turn * eye, turn * sun);
            assert!((turned.distance - still.distance).abs() < 1e-9);
            assert!((turned.sun_along - still.sun_along).abs() < 1e-12);
            assert!(turned.azimuth_axis().distance(turn * still.azimuth_axis()) < 1e-12);
        }
    }

    #[test]
    fn a_sun_behind_the_eye_has_no_azimuth() {
        let frame = AirFrame::new(DVec3::Z * 20_000.0, DVec3::Z);
        assert_eq!(frame.azimuth_axis(), DVec3::ZERO);
        assert!((frame.sun_along - 1.0).abs() < 1e-12);
    }
}
