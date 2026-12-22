use zenith_core::graph::{EncoderRecorder, PassError};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::texture::memory::MemoryCategory;
use zenith_core::texture::{GpuTexture, TextureSpec};
use zenith_core::{Gpu, shader, wgpu};

pub const LUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[derive(Debug)]
pub struct Lut<const N: usize> {
    entry: &'static str,
    textures: [GpuTexture; N],
    pipeline: RenderPipeline,
}

impl<const N: usize> Lut<N> {
    pub fn new(
        gpu: &Gpu,
        module: &wgpu::ShaderModule,
        entry: &'static str,
        layouts: &[&wgpu::BindGroupLayout],
        labels: [&'static str; N],
        (width, height): (u32, u32),
    ) -> Self {
        Self {
            entry,
            textures: labels.map(|label| {
                GpuTexture::new(
                    gpu,
                    &TextureSpec {
                        label,
                        width,
                        height,
                        format: LUT_FORMAT,
                        mip_levels: 1,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                    },
                    MemoryCategory::RenderTargets,
                )
            }),
            pipeline: shader::fullscreen_pipeline(
                gpu,
                &shader::FullscreenPipeline {
                    label: entry,
                    layout: &shader::pipeline_layout(gpu, entry, layouts),
                    module,
                    fragment_entry: entry,
                    formats: &[LUT_FORMAT; N],
                    blend: None,
                },
            ),
        }
    }

    pub fn views(&self) -> [&wgpu::TextureView; N] {
        self.textures.each_ref().map(|texture| &texture.view)
    }

    pub fn draw(
        &self,
        recorder: &mut EncoderRecorder<'_>,
        groups: &[&wgpu::BindGroup],
    ) -> Result<(), PassError> {
        let attachments = self.views().map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })
        });
        let mut raster = recorder.render_pass(self.entry, &attachments, None);
        raster.set_pipeline(self.pipeline.get()?);
        for (index, group) in (1..).zip(groups) {
            raster.set_bind_group(index, *group, &[]);
        }
        raster.fullscreen();
        Ok(())
    }
}
