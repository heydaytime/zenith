use zenith_core::pipeline::{ComputePipeline, StillCompiling};
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer, TrackedTexture};
use zenith_core::{Gpu, shader, wgpu};
use zenith_pbr::{CUBE_FORMAT, cube_view, layers_view};

use crate::rig::Studio;
use crate::shaders::ENV_PARTS;

pub const SPECULAR_SIZE: u32 = 256;
pub const SPECULAR_MIPS: u32 = 6;
pub const IRRADIANCE_SIZE: u32 = 32;
const SPECULAR_SAMPLES: u32 = 384;
const IRRADIANCE_SAMPLES: u32 = 256;
const GROUP: u32 = 8;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct BakeParams {
    face_size: u32,
    mip: u32,
    samples: u32,
    source_size: u32,
    roughness: f32,
    source_mips: f32,
    pad: [f32; 2],
}

#[derive(Debug)]
struct Job {
    group: wgpu::BindGroup,
    size: u32,
    specular: bool,
    _params: TrackedBuffer,
}

#[derive(Debug)]
pub struct Environment {
    pub specular: wgpu::TextureView,
    pub irradiance: wgpu::TextureView,
    studio: TrackedBuffer,
    jobs: Vec<Job>,
    bake_specular: ComputePipeline,
    bake_irradiance: ComputePipeline,
    _textures: [TrackedTexture; 2],
}

fn cube(gpu: &Gpu, label: &str, size: u32, mips: u32) -> TrackedTexture {
    gpu.texture(
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 6,
            },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: CUBE_FORMAT,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        MemoryCategory::Textures,
    )
}

fn storage_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: CUBE_FORMAT,
            view_dimension: wgpu::TextureViewDimension::D2Array,
        },
        count: None,
    }
}

fn pipeline(
    gpu: &Gpu,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
) -> ComputePipeline {
    gpu.compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("magazine.env"),
        layout: Some(layout),
        module,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    })
}

impl Environment {
    pub fn new(gpu: &Gpu) -> Self {
        let specular = cube(gpu, "magazine.env.specular", SPECULAR_SIZE, SPECULAR_MIPS);
        let irradiance = cube(gpu, "magazine.env.irradiance", IRRADIANCE_SIZE, 1);
        let studio = gpu.uniform_buffer::<Studio>("magazine.env.studio");
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("magazine.env"),
                entries: &[
                    shader::uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                    shader::uniform_entry(1, wgpu::ShaderStages::COMPUTE),
                    storage_entry(2),
                ],
            });
        let pipeline_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("magazine.env"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
        let module = shader::module(gpu, "magazine.env", &ENV_PARTS);
        let mut jobs = Vec::with_capacity(SPECULAR_MIPS as usize + 1);
        let mut job = |texture: &wgpu::Texture, mip: u32, params: BakeParams, specular: bool| {
            let buffer = gpu.buffer_init(
                "magazine.env.params",
                bytemuck::bytes_of(&params),
                wgpu::BufferUsages::UNIFORM,
                MemoryCategory::Buffers,
            );
            let view = layers_view(texture, mip);
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("magazine.env"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: studio.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                ],
            });
            jobs.push(Job {
                group,
                size: params.face_size,
                specular,
                _params: buffer,
            });
        };
        for mip in 0..SPECULAR_MIPS {
            let roughness = mip as f32 / (SPECULAR_MIPS - 1) as f32;
            job(
                &specular,
                mip,
                BakeParams {
                    face_size: SPECULAR_SIZE >> mip,
                    mip,
                    samples: (SPECULAR_SAMPLES as f32 * roughness.sqrt()).ceil() as u32,
                    roughness: roughness * roughness,
                    ..BakeParams::default()
                },
                true,
            );
        }
        job(
            &irradiance,
            0,
            BakeParams {
                face_size: IRRADIANCE_SIZE,
                samples: IRRADIANCE_SAMPLES,
                ..BakeParams::default()
            },
            false,
        );
        Self {
            specular: cube_view(&specular),
            irradiance: cube_view(&irradiance),
            studio,
            jobs,
            bake_specular: pipeline(gpu, &pipeline_layout, &module, "bake_specular"),
            bake_irradiance: pipeline(gpu, &pipeline_layout, &module, "bake_irradiance"),
            _textures: [specular, irradiance],
        }
    }

    pub fn max_lod() -> f32 {
        (SPECULAR_MIPS - 1) as f32
    }

    pub fn bake(&self, gpu: &Gpu, studio: &Studio) -> Result<(), StillCompiling> {
        gpu.queue
            .write_buffer(&self.studio, 0, bytemuck::bytes_of(studio));
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("magazine.env"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("magazine.env"),
                timestamp_writes: None,
            });
            for job in &self.jobs {
                let pipeline = if job.specular {
                    &self.bake_specular
                } else {
                    &self.bake_irradiance
                };
                pass.set_pipeline(pipeline.get()?);
                pass.set_bind_group(0, &job.group, &[]);
                let groups = job.size.div_ceil(GROUP);
                pass.dispatch_workgroups(groups, groups, 6);
            }
        }
        gpu.queue.submit([encoder.finish()]);
        Ok(())
    }
}
