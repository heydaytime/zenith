use crate::Gpu;
use crate::camera::CameraUniform;
use crate::texture::memory::TrackedBuffer;

pub const GLOBALS_GROUP: u32 = 0;

#[derive(Clone, Debug)]
pub struct Samplers {
    pub linear_clamp: wgpu::Sampler,
    pub linear_repeat: wgpu::Sampler,
    pub anisotropic_clamp: wgpu::Sampler,
    pub nearest_clamp: wgpu::Sampler,
}

impl Samplers {
    pub fn new(device: &wgpu::Device) -> Self {
        let linear = |label, address_mode, anisotropy_clamp| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: address_mode,
                address_mode_v: address_mode,
                address_mode_w: address_mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp,
                ..Default::default()
            })
        };
        Self {
            linear_clamp: linear("zenith.linear_clamp", wgpu::AddressMode::ClampToEdge, 1),
            linear_repeat: linear("zenith.linear_repeat", wgpu::AddressMode::Repeat, 1),
            anisotropic_clamp: linear(
                "zenith.anisotropic_clamp",
                wgpu::AddressMode::ClampToEdge,
                8,
            ),
            nearest_clamp: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("zenith.nearest_clamp"),
                ..Default::default()
            }),
        }
    }
}

pub fn globals_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let visibility =
        wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE;
    let sampler = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("zenith.globals"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<CameraUniform>() as u64
                    ),
                },
                count: None,
            },
            sampler(1),
            sampler(2),
            sampler(3),
            sampler(4),
        ],
    })
}

#[derive(Debug)]
pub struct FrameGlobals {
    buffer: TrackedBuffer,
    bind_group: wgpu::BindGroup,
}

impl FrameGlobals {
    pub fn new(gpu: &Gpu) -> Self {
        let buffer = gpu.uniform_buffer::<CameraUniform>("zenith.globals");
        let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zenith.globals"),
            layout: &gpu.globals_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&gpu.samplers.linear_clamp),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&gpu.samplers.linear_repeat),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&gpu.samplers.nearest_clamp),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&gpu.samplers.anisotropic_clamp),
                },
            ],
        });
        Self { buffer, bind_group }
    }

    pub fn write(&self, gpu: &Gpu, uniform: &CameraUniform) {
        gpu.queue
            .write_buffer(&self.buffer, 0, bytemuck::bytes_of(uniform));
    }

    pub fn bind_group(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }
}
