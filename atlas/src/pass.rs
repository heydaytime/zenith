use zenith_core::graph::{ColorLoad, Pass, PassCx, PassError, PassIo};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::{Gpu, shader, wgpu};
use zenith_stream::VirtualTexture;

use crate::AtlasWorld;

const SOURCE: &str = include_str!("atlas.wgsl");
pub const VT_GROUP: u32 = 2;
pub const BACKGROUND: [f32; 4] = [0.012, 0.016, 0.03, 1.0];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MapUniform {
    pub center: [f32; 2],
    pub pixel_uv: [f32; 2],
    pub half_screen: [f32; 2],
    pub probe_scale: f32,
    pub probe_shown: f32,
    pub background: [f32; 4],
}

pub fn sources(chunk: &str) -> [&str; 5] {
    [
        shader::GLOBALS,
        shader::FULLSCREEN,
        shader::COLOR,
        chunk,
        SOURCE,
    ]
}

pub fn probe_layout(gpu: &Gpu) -> wgpu::BindGroupLayout {
    let texture = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        },
        count: None,
    };
    gpu.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("atlas.probe"),
            entries: &[
                texture(0, wgpu::TextureViewDimension::D2),
                texture(1, wgpu::TextureViewDimension::D2),
                texture(2, wgpu::TextureViewDimension::D2),
                texture(3, wgpu::TextureViewDimension::D2Array),
            ],
        })
}

#[derive(Debug)]
pub struct AtlasPass {
    map: RenderPipeline,
    probe: RenderPipeline,
    uniform: TrackedBuffer,
    group: wgpu::BindGroup,
}

impl AtlasPass {
    pub fn new(
        gpu: &Gpu,
        format: wgpu::TextureFormat,
        vt: &VirtualTexture,
        probe: &wgpu::BindGroupLayout,
    ) -> Self {
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("atlas.map"),
                entries: &[shader::uniform_entry(0, wgpu::ShaderStages::FRAGMENT)],
            });
        let uniform = gpu.uniform_buffer::<MapUniform>("atlas.map");
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("atlas.map"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let chunk = VirtualTexture::wgsl(VT_GROUP);
        let module = shader::module(gpu, "atlas", &sources(&chunk));
        let pipeline = |label, groups: &[&wgpu::BindGroupLayout], entry| {
            shader::fullscreen_pipeline(
                gpu,
                &shader::FullscreenPipeline {
                    label,
                    layout: &shader::pipeline_layout(gpu, label, groups),
                    module: &module,
                    fragment_entry: entry,
                    formats: &[format],
                    blend: None,
                },
            )
        };
        Self {
            map: pipeline("atlas.map", &[&layout, vt.layout()], "fs_map"),
            probe: pipeline("atlas.probe", &[&layout, vt.layout(), probe], "fs_probe"),
            uniform,
            group,
        }
    }
}

impl Pass<AtlasWorld> for AtlasPass {
    fn name(&self) -> &'static str {
        "atlas.map"
    }

    fn declare(&self, io: &mut PassIo) {
        io.output(ColorLoad::Clear(wgpu::Color {
            r: f64::from(BACKGROUND[0]),
            g: f64::from(BACKGROUND[1]),
            b: f64::from(BACKGROUND[2]),
            a: 1.0,
        }));
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &AtlasWorld) -> Result<(), PassError> {
        let Some(pages) = world.vt.bind_group() else {
            return Err(cx.fail("the page pool is allocated by the first update"));
        };
        cx.gpu
            .queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&world.map));
        let raster = cx.raster()?;
        raster.set_bind_group(1, &self.group, &[]);
        raster.set_bind_group(VT_GROUP, pages, &[]);
        raster.set_pipeline(self.map.get()?);
        raster.fullscreen();
        if let Some(group) = &world.probe {
            raster.set_bind_group(3, group, &[]);
            raster.set_pipeline(self.probe.get()?);
            raster.fullscreen();
        }
        Ok(())
    }
}
