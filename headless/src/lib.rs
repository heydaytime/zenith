mod assets;
mod decode;
mod golden;
mod image;
mod reel;

pub use assets::{BOOTSTRAP_HINT, FileAssets};
pub use decode::decode_image;
pub use golden::{BLESS_VARIABLE, Comparison, GoldenError, Tolerance, assert_golden, compare};
pub use image::{RgbaImage, decode_png};
pub use reel::Reel;

use std::path::{Path, PathBuf};
use std::time::Instant;

use zenith_core::assets::AssetServer;
use zenith_core::frame::{FrameClock, FrameStats};
use zenith_core::glam::UVec2;
use zenith_core::gpu::GpuError;
use zenith_core::input::InputState;
use zenith_core::quality::Quality;
use zenith_core::scene::{RenderCx, RenderTarget, Scene, SceneInit, UpdateCx};
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer, TrackedTexture};
use zenith_core::{Gpu, ZenithError, wgpu};

pub const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[derive(Debug, thiserror::Error)]
pub enum HeadlessError {
    #[error(transparent)]
    Gpu(#[from] GpuError),
    #[error(transparent)]
    Zenith(#[from] ZenithError),
    #[error("GPU poll failed: {0}")]
    Poll(#[from] wgpu::PollError),
    #[error("reading back the frame failed")]
    Readback,
    #[error("{path}: {message}")]
    Io { path: String, message: String },
    #[error("encoding {path} failed: {message}")]
    Encode { path: String, message: String },
    #[error("decoding {path} failed: {message}")]
    Decode { path: String, message: String },
}

impl HeadlessError {
    pub(crate) fn io(path: &Path, error: &std::io::Error) -> Self {
        Self::Io {
            path: path.display().to_string(),
            message: error.to_string(),
        }
    }
}

impl From<zenith_core::assets::AssetError> for HeadlessError {
    fn from(error: zenith_core::assets::AssetError) -> Self {
        Self::Zenith(error.into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderSpec {
    pub size: UVec2,
    pub frames: u32,
    pub dt: f32,
    pub quality: Quality,
    pub pixel_ratio: f32,
}

impl RenderSpec {
    pub fn new(width: u32, height: u32, frames: u32, dt: f32) -> Self {
        Self {
            size: UVec2::new(width, height),
            frames,
            dt,
            quality: Quality::TOP,
            pixel_ratio: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    pub image: RgbaImage,
    pub cpu_ms_per_frame: f64,
}

#[derive(Debug)]
pub struct Offscreen {
    texture: TrackedTexture,
    view: wgpu::TextureView,
    readback: TrackedBuffer,
    size: UVec2,
    padded_row: u32,
}

impl Offscreen {
    pub fn size(&self) -> UVec2 {
        self.size
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
}

pub fn default_asset_root() -> PathBuf {
    std::env::var_os("ZENITH_ASSETS").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets"),
        PathBuf::from,
    )
}

#[derive(Debug)]
pub struct Headless {
    gpu: Gpu,
    assets: AssetServer,
    stats: FrameStats,
    clock: FrameClock,
    input: InputState,
}

impl Headless {
    pub fn new() -> Result<Self, HeadlessError> {
        Self::with_asset_root(default_asset_root())
    }

    pub fn with_asset_root(root: PathBuf) -> Result<Self, HeadlessError> {
        let gpu = pollster::block_on(Gpu::request(Gpu::native_instance(), None))?;
        Ok(Self::of(gpu, root))
    }

    pub fn of(gpu: Gpu, root: PathBuf) -> Self {
        let assets = AssetServer::new(&gpu, Box::new(FileAssets::new(root)));
        Self {
            gpu,
            assets,
            stats: FrameStats::default(),
            clock: FrameClock::default(),
            input: InputState::default(),
        }
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub fn assets(&mut self) -> &mut AssetServer {
        &mut self.assets
    }

    pub fn init(&mut self) -> SceneInit<'_> {
        SceneInit {
            output_format: OUTPUT_FORMAT,
            gpu: &self.gpu,
            assets: &mut self.assets,
        }
    }

    pub fn stats(&self) -> &FrameStats {
        &self.stats
    }

    pub fn offscreen(&self, size: UVec2) -> Offscreen {
        let size = size.max(UVec2::ONE);
        let texture = self.gpu.texture(
            &wgpu::TextureDescriptor {
                label: Some("headless.output"),
                size: wgpu::Extent3d {
                    width: size.x,
                    height: size.y,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: OUTPUT_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            MemoryCategory::RenderTargets,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let padded_row = (size.x * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = self.gpu.buffer(
            "headless.readback",
            u64::from(padded_row) * u64::from(size.y),
            wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            MemoryCategory::Readback,
        );
        Offscreen {
            texture,
            view,
            readback,
            size,
            padded_row,
        }
    }

    pub(crate) fn submit<S: Scene + ?Sized>(
        &mut self,
        scene: &mut S,
        target: &Offscreen,
        dt: f32,
        render_scale: f32,
    ) -> Result<(), HeadlessError> {
        let time = self.clock.advance(dt);
        scene.update(&mut UpdateCx {
            gpu: &self.gpu,
            time,
            input: &self.input,
            assets: &mut self.assets,
            output_extent: target.size,
        })?;
        self.assets.block_until_ready(&self.gpu)?;
        scene.render(&mut RenderCx {
            gpu: &self.gpu,
            time,
            output: RenderTarget {
                view: &target.view,
                format: OUTPUT_FORMAT,
                extent: target.size,
            },
            render_scale,
            assets: &self.assets,
            stats: &mut self.stats,
        })?;
        Ok(())
    }

    pub fn frame<S: Scene + ?Sized>(
        &mut self,
        scene: &mut S,
        target: &Offscreen,
        dt: f32,
        render_scale: f32,
    ) -> Result<f64, HeadlessError> {
        let started = Instant::now();
        self.submit(scene, target, dt, render_scale)?;
        let cpu_ms = started.elapsed().as_secs_f64() * 1000.0;
        self.gpu.wait_idle()?;
        self.stats.record_frame(dt * 1000.0, cpu_ms as f32);
        self.gpu.check().map_err(ZenithError::from)?;
        Ok(cpu_ms)
    }

    pub(crate) fn copy(&self, target: &Offscreen) -> Option<wgpu::SubmissionIndex> {
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("headless.readback"),
            });
        encoder.copy_texture_to_buffer(
            target.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &target.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.padded_row),
                    rows_per_image: Some(target.size.y),
                },
            },
            target.texture.size(),
        );
        self.gpu.queue.submit(std::iter::once(encoder.finish()))
    }

    pub fn read(&self, target: &Offscreen) -> Result<RgbaImage, HeadlessError> {
        self.copy(target);
        let (sender, receiver) = std::sync::mpsc::channel();
        target
            .readback
            .map_async(wgpu::MapMode::Read, .., move |result| {
                let _ignored = sender.send(result);
            });
        self.gpu.wait_idle()?;
        receiver
            .recv()
            .map_err(|_| HeadlessError::Readback)?
            .map_err(|_| HeadlessError::Readback)?;
        let row_bytes = (target.size.x * 4) as usize;
        let mut pixels = Vec::with_capacity(row_bytes * target.size.y as usize);
        {
            let mapped = target
                .readback
                .get_mapped_range(..)
                .map_err(|_| HeadlessError::Readback)?;
            for row in mapped.chunks(target.padded_row as usize) {
                pixels.extend_from_slice(&row[..row_bytes]);
            }
        }
        target.readback.unmap();
        Ok(RgbaImage {
            width: target.size.x,
            height: target.size.y,
            pixels,
        })
    }

    pub fn render<S: Scene + ?Sized>(
        &mut self,
        scene: &mut S,
        spec: &RenderSpec,
    ) -> Result<Rendered, HeadlessError> {
        let target = self.offscreen(spec.size);
        let recipe = scene.set_quality(spec.quality);
        let mut cpu_total = 0.0;
        for _ in 0..spec.frames.max(1) {
            let render_scale = recipe.render_scale(spec.pixel_ratio, scene.at_rest());
            cpu_total += self.frame(scene, &target, spec.dt, render_scale)?;
        }
        Ok(Rendered {
            image: self.read(&target)?,
            cpu_ms_per_frame: cpu_total / f64::from(spec.frames.max(1)),
        })
    }
}
