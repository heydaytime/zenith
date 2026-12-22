use glam::UVec2;

use crate::Gpu;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SurfaceError {
    #[error("the surface offers no formats for this adapter")]
    Unsupported,
    #[error("the surface was lost")]
    Lost,
    #[error("acquiring the surface texture raised a validation error")]
    Validation,
    #[error("the surface cannot composite premultiplied alpha")]
    NoPremultipliedAlpha,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceAlpha {
    Opaque,
    Premultiplied,
}

#[derive(Debug)]
pub struct RenderSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

#[derive(Debug)]
pub struct SurfaceFrame {
    texture: wgpu::SurfaceTexture,
    pub view: wgpu::TextureView,
}

impl SurfaceFrame {
    pub fn present(self, gpu: &Gpu) {
        gpu.queue.present(self.texture);
    }
}

impl RenderSurface {
    pub fn new(
        gpu: &Gpu,
        surface: wgpu::Surface<'static>,
        size: UVec2,
        alpha: SurfaceAlpha,
    ) -> Result<Self, SurfaceError> {
        let size = size.max(UVec2::ONE);
        let mut config = surface
            .get_default_config(&gpu.adapter, size.x, size.y)
            .ok_or(SurfaceError::Unsupported)?;
        let capabilities = surface.get_capabilities(&gpu.adapter);
        if let Some(linear) = capabilities
            .formats
            .iter()
            .find(|format| !format.has_srgb_suffix())
        {
            config.format = *linear;
        }
        config.present_mode = wgpu::PresentMode::Fifo;
        let offered = |mode| capabilities.alpha_modes.contains(&mode);
        config.alpha_mode = match alpha {
            SurfaceAlpha::Opaque if offered(wgpu::CompositeAlphaMode::Opaque) => {
                wgpu::CompositeAlphaMode::Opaque
            }
            SurfaceAlpha::Opaque => config.alpha_mode,
            SurfaceAlpha::Premultiplied if offered(wgpu::CompositeAlphaMode::PreMultiplied) => {
                wgpu::CompositeAlphaMode::PreMultiplied
            }
            SurfaceAlpha::Premultiplied => return Err(SurfaceError::NoPremultipliedAlpha),
        };
        surface.configure(&gpu.device, &config);
        Ok(Self { surface, config })
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    pub fn size(&self) -> UVec2 {
        UVec2::new(self.config.width, self.config.height)
    }

    pub fn resize(&mut self, gpu: &Gpu, size: UVec2) {
        let size = size.max(UVec2::ONE);
        if size == self.size() {
            return;
        }
        self.config.width = size.x;
        self.config.height = size.y;
        self.surface.configure(&gpu.device, &self.config);
    }

    pub fn acquire(&mut self, gpu: &Gpu) -> Result<Option<SurfaceFrame>, SurfaceError> {
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) => texture,
            wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                drop(texture);
                self.surface.configure(&gpu.device, &self.config);
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&gpu.device, &self.config);
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Lost => return Err(SurfaceError::Lost),
            wgpu::CurrentSurfaceTexture::Validation => return Err(SurfaceError::Validation),
        };
        let view = texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        Ok(Some(SurfaceFrame { texture, view }))
    }
}
