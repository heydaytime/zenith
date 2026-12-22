use zenith_core::graph::{ColorLoad, DepthLoad, Pass, PassCx, PassError, PassIo, TargetId};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::{Gpu, shader, wgpu};
use zenith_stream::VirtualTexture;

use crate::PlanetWorld;
use crate::atmosphere::atmosphere_layout;
use crate::shaders::{VT_GROUP, planet_parts};
use crate::textures::EarthViews;

pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub const FLAG_CLOUDS: u32 = 1;
pub const FLAG_CLOUD_RELIEF: u32 = 2;
pub const FLAG_MILKY_WAY: u32 = 4;
pub const FLAG_AIRGLOW: u32 = 8;
pub const FLAG_STREAM: u32 = 16;
pub const FLAG_TILES: u32 = 32;
pub const FLAG_SPACE: u32 = 64;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ViewUniform {
    pub eye: [f32; 4],
    pub right: [f32; 4],
    pub up: [f32; 4],
    pub forward: [f32; 4],
    pub sun: [f32; 4],
    pub surface: [f32; 4],
    pub lights: [f32; 4],
    pub sky: [f32; 4],
    pub celestial: [[f32; 4]; 3],
    pub flags: [u32; 4],
    pub stream: [f32; 4],
    pub lens: [f32; 4],
    pub halo: [f32; 4],
    pub air: [f32; 4],
}

#[derive(Debug)]
pub struct PlanetPipeline {
    pipeline: RenderPipeline,
    pub atmosphere_layout: wgpu::BindGroupLayout,
    earth_layout: wgpu::BindGroupLayout,
}

#[derive(Debug)]
pub struct PlanetPass {
    output: TargetId,
    depth: TargetId,
    pipeline: PlanetPipeline,
    atmosphere: wgpu::BindGroup,
    earth: wgpu::BindGroup,
    view: TrackedBuffer,
    sampler: wgpu::Sampler,
    page_sampler: wgpu::Sampler,
}

fn filtering(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn anisotropic(gpu: &Gpu, label: &str, wrap_u: wgpu::AddressMode, clamp: u16) -> wgpu::Sampler {
    gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u: wrap_u,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: clamp,
        ..Default::default()
    })
}

#[derive(Debug)]
pub struct EarthBindings<'a> {
    pub views: EarthViews<'a>,
    pub arrivals: &'a wgpu::Buffer,
}

impl PlanetPipeline {
    pub fn new(gpu: &Gpu, vt: &VirtualTexture) -> Self {
        let visibility = wgpu::ShaderStages::FRAGMENT;
        let earth_layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("planet.earth"),
                entries: &[
                    shader::uniform_entry(0, visibility),
                    shader::texture_entry(1, visibility),
                    shader::texture_entry(2, visibility),
                    shader::texture_entry(3, visibility),
                    shader::texture_entry(4, visibility),
                    shader::texture_entry(5, visibility),
                    filtering(6, visibility),
                    filtering(7, visibility),
                    shader::storage_entry(8, visibility, true),
                ],
            });
        let atmosphere_layout = atmosphere_layout(gpu, "planet.air", 6);
        let layout = shader::pipeline_layout(
            gpu,
            "planet",
            &[&atmosphere_layout, &earth_layout, vt.layout()],
        );
        let chunk = VirtualTexture::wgsl(VT_GROUP);
        let module = shader::module(gpu, "planet", &planet_parts(&chunk));
        let pipeline = shader::mesh_pipeline(
            gpu,
            &shader::MeshPipeline {
                label: "planet",
                layout: &layout,
                module: &module,
                vertex_entry: shader::FULLSCREEN_ENTRY,
                fragment_entry: "fs_planet",
                buffers: &[],
                format: HDR_FORMAT,
                samples: 1,
                depth: Some(wgpu::DepthStencilState {
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    ..shader::reverse_z_depth(true)
                }),
                cull: None,
                blend: None,
            },
        );
        Self {
            pipeline,
            atmosphere_layout,
            earth_layout,
        }
    }
}

impl PlanetPass {
    pub fn new(
        gpu: &Gpu,
        (output, depth): (TargetId, TargetId),
        pipeline: PlanetPipeline,
        atmosphere: wgpu::BindGroup,
        bindings: &EarthBindings<'_>,
    ) -> Self {
        let sampler = anisotropic(gpu, "planet.earth", wgpu::AddressMode::Repeat, 16);
        let page_sampler = anisotropic(
            gpu,
            "planet.pages",
            wgpu::AddressMode::ClampToEdge,
            crate::stream::ANISOTROPY as u16,
        );
        let view = gpu.uniform_buffer::<ViewUniform>("planet.view");
        let earth = earth_group(
            gpu,
            &pipeline.earth_layout,
            &view,
            (&sampler, &page_sampler),
            bindings,
        );
        Self {
            output,
            depth,
            pipeline,
            atmosphere,
            earth,
            view,
            sampler,
            page_sampler,
        }
    }

    pub fn rebind(&mut self, gpu: &Gpu, bindings: &EarthBindings<'_>) {
        self.earth = earth_group(
            gpu,
            &self.pipeline.earth_layout,
            &self.view,
            (&self.sampler, &self.page_sampler),
            bindings,
        );
    }
}

fn earth_group(
    gpu: &Gpu,
    layout: &wgpu::BindGroupLayout,
    view: &TrackedBuffer,
    (sampler, page_sampler): (&wgpu::Sampler, &wgpu::Sampler),
    bindings: &EarthBindings<'_>,
) -> wgpu::BindGroup {
    let texture = |binding, view| wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    };
    let views = &bindings.views;
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("planet.earth"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: view.as_entire_binding(),
            },
            texture(1, views.day),
            texture(2, views.night),
            texture(3, views.clouds),
            texture(4, views.surface),
            texture(5, views.bathymetry),
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::Sampler(page_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: bindings.arrivals.as_entire_binding(),
            },
        ],
    })
}

impl Pass<PlanetWorld> for PlanetPass {
    fn name(&self) -> &'static str {
        "planet.scene"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.output, ColorLoad::Clear(wgpu::Color::BLACK))
            .depth(self.depth, DepthLoad::Clear(0.0));
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &PlanetWorld) -> Result<(), PassError> {
        let Some(pages) = world.stream.vt().bind_group() else {
            return Err(cx.fail("the page pool is allocated by the first update"));
        };
        cx.gpu
            .queue
            .write_buffer(&self.view, 0, bytemuck::bytes_of(&world.frame.view));
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.pipeline.get()?);
        raster.set_bind_group(1, &self.atmosphere, &[]);
        raster.set_bind_group(2, &self.earth, &[]);
        raster.set_bind_group(VT_GROUP, pages, &[]);
        raster.fullscreen();
        Ok(())
    }
}
