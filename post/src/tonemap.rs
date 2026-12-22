use zenith_core::Gpu;
use zenith_core::graph::{
    ColorLoad, Graph, Pass, PassCx, PassError, PassHandle, PassIo, ResizeCx, TargetId,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::shader;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::wgpu;

const SOURCE: &str = include_str!("tonemap.wgsl");
pub(crate) const CURVES: &str = include_str!("curves.wgsl");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tonemapper {
    AgX,
    PbrNeutral,
    Clamp,
}

impl Tonemapper {
    pub(crate) const fn code(self) -> u32 {
        match self {
            Self::AgX => 0,
            Self::PbrNeutral => 1,
            Self::Clamp => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TonemapSettings {
    pub exposure: f32,
    pub tonemapper: Tonemapper,
    pub bloom_strength: f32,
    pub vignette: f32,
    pub dither: bool,
}

impl Default for TonemapSettings {
    fn default() -> Self {
        Self {
            exposure: 1.0,
            tonemapper: Tonemapper::AgX,
            bloom_strength: 0.06,
            vignette: 0.35,
            dither: true,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    exposure: f32,
    bloom_strength: f32,
    curve: u32,
    vignette: f32,
    dither: f32,
    srgb_target: u32,
    pad: [f32; 2],
}

#[derive(Debug)]
pub struct Tonemap {
    pub settings: TonemapSettings,
    input: TargetId,
    bloom: Option<TargetId>,
    layout: wgpu::BindGroupLayout,
    params: TrackedBuffer,
    format: wgpu::TextureFormat,
    pipeline: RenderPipeline,
    group: Option<wgpu::BindGroup>,
    bloom_levels: u32,
}

impl Tonemap {
    pub fn add<W: 'static>(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        input: TargetId,
        bloom: Option<TargetId>,
        settings: TonemapSettings,
    ) -> PassHandle<Self> {
        let visibility = wgpu::ShaderStages::FRAGMENT;
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("tonemap"),
                entries: &[
                    shader::texture_entry(0, visibility),
                    shader::texture_entry(1, visibility),
                    shader::uniform_entry(2, visibility),
                ],
            });
        let pipeline_layout = shader::pipeline_layout(gpu, "tonemap", &[&layout]);
        let module = shader::module(
            gpu,
            "tonemap",
            &[
                shader::GLOBALS,
                shader::FULLSCREEN,
                shader::COLOR,
                shader::MATH,
                CURVES,
                SOURCE,
            ],
        );
        let format = graph.output_format();
        let pipeline = shader::fullscreen_pipeline(
            gpu,
            &shader::FullscreenPipeline {
                label: "tonemap",
                layout: &pipeline_layout,
                module: &module,
                fragment_entry: "tonemap",
                formats: &[format],
                blend: None,
            },
        );
        graph.add_pass(Self {
            settings,
            input,
            bloom,
            layout,
            params: gpu.uniform_buffer::<Params>("tonemap.params"),
            format,
            pipeline,
            group: None,
            bloom_levels: 1,
        })
    }

    fn params(&self, srgb_target: bool) -> Params {
        let bloom_strength = if self.bloom.is_some() {
            (self.settings.bloom_strength / self.bloom_levels as f32).min(1.0)
        } else {
            0.0
        };
        Params {
            exposure: self.settings.exposure,
            bloom_strength,
            curve: self.settings.tonemapper.code(),
            vignette: self.settings.vignette,
            dither: if self.settings.dither { 1.0 } else { 0.0 },
            srgb_target: u32::from(srgb_target),
            pad: [0.0; 2],
        }
    }
}

impl<W> Pass<W> for Tonemap {
    fn name(&self) -> &'static str {
        "tonemap"
    }

    fn declare(&self, io: &mut PassIo) {
        io.output(ColorLoad::Clear(wgpu::Color::BLACK))
            .sample(self.input);
        if let Some(bloom) = self.bloom {
            io.sample_mip(bloom, 0);
        }
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let scene = cx.view(self.input)?;
        let (glow, levels) = match self.bloom {
            Some(bloom) => (cx.mip_view(bloom, 0)?, cx.targets.mip_count(bloom)),
            None => (scene, 1),
        };
        self.bloom_levels = levels;
        self.group = Some(cx.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tonemap"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(scene),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(glow),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.params.as_entire_binding(),
                },
            ],
        }));
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &W) -> Result<(), PassError> {
        let Some(group) = &self.group else {
            return Err(cx.fail("executed before resize built its bind group"));
        };
        let params = self.params(self.format.has_srgb_suffix());
        cx.gpu
            .queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.fullscreen();
        Ok(())
    }
}
