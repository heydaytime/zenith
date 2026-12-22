use zenith_core::graph::{Pass, PassCx, PassError, PassIo};
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::{Gpu, shader, wgpu};

use crate::PlanetWorld;
use crate::air::AirTable;
use crate::lut::Lut;
use crate::shaders::LUT_PARTS;

pub const TRANSMITTANCE_SIZE: (u32, u32) = (256, 64);
pub const SCATTERING_SIZE: (u32, u32) = (32, 32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Atmosphere {
    pub bottom_radius: f32,
    pub top_radius: f32,
    pub rayleigh_scattering: [f32; 3],
    pub rayleigh_scale_height: f32,
    pub mie_scattering: f32,
    pub mie_absorption: f32,
    pub mie_asymmetry: f32,
    pub mie_scale_height: f32,
    pub ozone_absorption: [f32; 3],
    pub ozone_center: f32,
    pub ozone_half_width: f32,
    pub ground_albedo: f32,
    pub sun_angular_radius: f32,
}

impl Atmosphere {
    pub const EARTH: Self = Self {
        bottom_radius: 6360.0,
        top_radius: 6460.0,
        rayleigh_scattering: [5.802e-3, 13.558e-3, 33.1e-3],
        rayleigh_scale_height: 8.0,
        mie_scattering: 3.996e-3,
        mie_absorption: 0.444e-3,
        mie_asymmetry: 0.8,
        mie_scale_height: 1.2,
        ozone_absorption: [2.3e-3, 1.6e-3, 0.17e-3],
        ozone_center: 25.0,
        ozone_half_width: 15.0,
        ground_albedo: 0.3,
        sun_angular_radius: 0.004_654,
    };

    pub fn uniform(&self) -> AtmosphereUniform {
        let [r, g, b] = self.rayleigh_scattering;
        let [oz_r, oz_g, oz_b] = self.ozone_absorption;
        AtmosphereUniform {
            rayleigh: [r, g, b, self.rayleigh_scale_height.recip()],
            mie: [
                self.mie_scattering,
                self.mie_absorption,
                self.mie_asymmetry,
                self.mie_scale_height.recip(),
            ],
            ozone: [oz_r, oz_g, oz_b, 0.0],
            shape: [
                self.bottom_radius,
                self.top_radius,
                self.ozone_center,
                self.ozone_half_width,
            ],
            ground: [
                self.ground_albedo,
                self.ground_albedo,
                self.ground_albedo,
                self.sun_angular_radius,
            ],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct AtmosphereUniform {
    rayleigh: [f32; 4],
    mie: [f32; 4],
    ozone: [f32; 4],
    shape: [f32; 4],
    ground: [f32; 4],
}

#[derive(Debug)]
pub struct AtmospherePass {
    uniform: TrackedBuffer,
    transmittance: Lut<1>,
    transmittance_group: wgpu::BindGroup,
    scattering: Lut<2>,
    scattering_group: wgpu::BindGroup,
    shared: wgpu::BindGroup,
    air: AirTable,
    planet: wgpu::BindGroup,
    built: Option<AtmosphereUniform>,
}

fn entries<'a>(
    uniform: &'a TrackedBuffer,
    views: &[&'a wgpu::TextureView],
) -> Vec<wgpu::BindGroupEntry<'a>> {
    let mut entries = Vec::with_capacity(views.len() + 1);
    entries.push(wgpu::BindGroupEntry {
        binding: 0,
        resource: uniform.as_entire_binding(),
    });
    for (binding, view) in (1..).zip(views) {
        entries.push(wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        });
    }
    entries
}

pub fn atmosphere_layout(gpu: &Gpu, label: &str, textures: u32) -> wgpu::BindGroupLayout {
    let visibility = wgpu::ShaderStages::FRAGMENT;
    let mut layout_entries = vec![shader::uniform_entry(0, visibility)];
    layout_entries.extend((1..=textures).map(|binding| shader::texture_entry(binding, visibility)));
    gpu.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &layout_entries,
        })
}

impl AtmospherePass {
    pub fn new(gpu: &Gpu, planet_layout: &wgpu::BindGroupLayout) -> Self {
        let uniform = gpu.uniform_buffer::<AtmosphereUniform>("planet.atmosphere");
        let module = shader::module(gpu, "planet.luts", &LUT_PARTS);
        let own_layout = atmosphere_layout(gpu, "planet.transmittance", 0);
        let sampled_layout = atmosphere_layout(gpu, "planet.scattering", 1);
        let shared_layout = atmosphere_layout(gpu, "planet.atmosphere", 3);
        let transmittance = Lut::new(
            gpu,
            &module,
            "build_transmittance",
            &[&own_layout],
            ["planet.transmittance"],
            TRANSMITTANCE_SIZE,
        );
        let scattering = Lut::new(
            gpu,
            &module,
            "build_scattering",
            &[&sampled_layout],
            ["planet.multiscattering", "planet.irradiance"],
            SCATTERING_SIZE,
        );
        let air = AirTable::new(gpu, &shared_layout);
        let group = |layout: &wgpu::BindGroupLayout, label, views: &[&wgpu::TextureView]| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &entries(&uniform, views),
            })
        };
        let [through] = transmittance.views();
        let [multiple, irradiance] = scattering.views();
        let [near, far, total] = air.views();
        Self {
            transmittance_group: group(&own_layout, "planet.transmittance", &[]),
            scattering_group: group(&sampled_layout, "planet.scattering", &[through]),
            shared: group(
                &shared_layout,
                "planet.atmosphere",
                &[through, multiple, irradiance],
            ),
            planet: group(
                planet_layout,
                "planet.atmosphere",
                &[through, multiple, irradiance, near, far, total],
            ),
            uniform,
            transmittance,
            scattering,
            air,
            built: None,
        }
    }

    pub fn planet_group(&self) -> wgpu::BindGroup {
        self.planet.clone()
    }
}

impl Pass<PlanetWorld> for AtmospherePass {
    fn name(&self) -> &'static str {
        "planet.atmosphere"
    }

    fn declare(&self, io: &mut PassIo) {
        io.encoder();
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &PlanetWorld) -> Result<(), PassError> {
        let (atmosphere, air) = (&world.frame.atmosphere, &world.frame.air);
        let changed = self.built.as_ref() != Some(atmosphere);
        if !changed && !self.air.pending(air) {
            return Ok(());
        }
        let gpu = cx.gpu;
        let recorder = cx.encoder()?;
        if changed {
            gpu.queue
                .write_buffer(&self.uniform, 0, bytemuck::bytes_of(atmosphere));
            self.transmittance
                .draw(recorder, &[&self.transmittance_group])?;
            self.scattering.draw(recorder, &[&self.scattering_group])?;
        }
        self.air.build(gpu, recorder, &self.shared, air)?;
        self.built = Some(*atmosphere);
        Ok(())
    }
}
