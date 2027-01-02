use std::sync::mpsc;
use std::time::{Duration, Instant};

use zenith_core::assets::{AssetError, AssetServer};
use zenith_core::camera::{Camera, CameraHistory};
use zenith_core::frame::{FrameClock, FrameStats};
use zenith_core::glam::{UVec2, Vec3};
use zenith_core::gpu::GpuError;
use zenith_core::graph::Graph;
use zenith_core::scene::{RenderCx, RenderTarget};
use zenith_core::{Gpu, ZenithError, wgpu};
use zenith_headless::{FileAssets, RgbaImage};
use zenith_pbr::hdr::HdrImage;
use zenith_pbr::{PbrConfig, PbrError, PbrScene, PbrWorld, add_passes};
use zenith_post::{Accumulate, AccumulateSettings, jitter};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

#[derive(Debug, thiserror::Error)]
pub enum StudioError {
    #[error(transparent)]
    Gpu(#[from] GpuError),
    #[error(transparent)]
    Zenith(#[from] ZenithError),
    #[error(transparent)]
    Pbr(#[from] PbrError),
    #[error(transparent)]
    Assets(#[from] AssetError),
    #[error("GPU poll failed: {0}")]
    Poll(#[from] wgpu::PollError),
    #[error("reading back the picture failed")]
    Readback,
}

#[derive(Debug)]
pub struct World {
    pub scene: PbrScene,
    share: AccumulateSettings,
}

impl PbrWorld for World {
    fn pbr(&self) -> &PbrScene {
        &self.scene
    }
}

#[derive(Debug)]
pub struct Stage {
    graph: Graph<World>,
    pub world: World,
    pub camera: Camera,
    history: CameraHistory,
}

#[derive(Clone, Debug)]
pub struct Picture {
    pub size: UVec2,
    pub pixels: Vec<Vec3>,
    pub took: Duration,
}

impl Picture {
    pub fn mean(&self) -> Vec3 {
        self.pixels.iter().sum::<Vec3>() / self.pixels.len() as f32
    }

    pub fn developed(&self) -> RgbaImage {
        let pixels = self
            .pixels
            .iter()
            .flat_map(|light| {
                let mapped =
                    (light * (2.51 * light + 0.03)) / (light * (2.43 * light + 0.59) + 0.14);
                let code = |x: f32| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
                [code(mapped.x), code(mapped.y), code(mapped.z), u8::MAX]
            })
            .collect();
        RgbaImage {
            width: self.size.x,
            height: self.size.y,
            pixels,
        }
    }
}

fn open_traced() -> Result<Gpu, GpuError> {
    #[expect(unsafe_code, reason = "wgpu asks for this before it traces rays")]
    let experimental = unsafe { wgpu::ExperimentalFeatures::enabled() };
    pollster::block_on(Gpu::request_traced(
        Gpu::native_instance(),
        None,
        experimental,
    ))
}

#[derive(Debug)]
pub struct Studio {
    gpu: Gpu,
    assets: AssetServer,
    stats: FrameStats,
    clock: FrameClock,
}

impl Studio {
    pub fn open() -> Result<Self, StudioError> {
        let gpu = open_traced()?;
        let assets = AssetServer::new(
            &gpu,
            Box::new(FileAssets::new(zenith_headless::default_asset_root())),
        );
        Ok(Self {
            gpu,
            assets,
            stats: FrameStats::default(),
            clock: FrameClock::default(),
        })
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub fn scene(&self, trace: bool, sky: impl Fn(Vec3) -> Vec3) -> PbrScene {
        let mut scene = PbrScene::new(
            &self.gpu,
            PbrConfig {
                trace,
                max_instances: 1024,
                max_skinned_vertices: 1 << 18,
                max_joints: 1024,
                environment_size: 128,
                ..PbrConfig::default()
            },
        );
        scene.set_environment(&self.gpu, &HdrImage::paint(256, 128, sky));
        scene
    }

    pub fn stage(&self, scene: PbrScene, camera: Camera) -> Stage {
        let mut graph = Graph::new(&self.gpu, FORMAT);
        let (passes, _) = add_passes(&mut graph, &self.gpu, &scene, None, false);
        Accumulate::add(&mut graph, &self.gpu, passes.output, |world: &World| {
            world.share
        });
        Stage {
            graph,
            world: World {
                scene,
                share: AccumulateSettings {
                    first: true,
                    weight: 1.0,
                    brightest: 1.0e4,
                },
            },
            camera,
            history: CameraHistory::default(),
        }
    }

    fn draw(
        &mut self,
        stage: &mut Stage,
        view: &wgpu::TextureView,
        size: UVec2,
    ) -> Result<(), StudioError> {
        let time = self.clock.advance(1.0 / 60.0);
        stage
            .world
            .scene
            .prepare(&self.gpu, &self.assets, &stage.camera, size)?;
        let Stage {
            graph,
            world,
            camera,
            history,
        } = stage;
        graph
            .render(
                &mut RenderCx {
                    gpu: &self.gpu,
                    time,
                    output: RenderTarget {
                        view,
                        format: FORMAT,
                        extent: size,
                    },
                    render_scale: 1.0,
                    assets: &self.assets,
                    stats: &mut self.stats,
                },
                world,
                |extent| history.uniform(camera, extent, time, 1.0),
            )
            .map_err(ZenithError::from)?;
        Ok(())
    }

    pub fn shoot(
        &mut self,
        stage: &mut Stage,
        size: UVec2,
        samples: u32,
    ) -> Result<Picture, StudioError> {
        self.film(stage, size, samples, |_, _| Ok(()))
    }

    pub fn film(
        &mut self,
        stage: &mut Stage,
        size: UVec2,
        samples: u32,
        mut pose: impl FnMut(&mut PbrScene, u32) -> Result<(), PbrError>,
    ) -> Result<Picture, StudioError> {
        self.assets.block_until_ready(&self.gpu)?;
        let row = (size.x * 16).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let extent = wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        };
        let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rays.picture"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        stage.world.share = AccumulateSettings {
            first: true,
            weight: 1.0,
            brightest: 1.0e4,
        };
        for _ in 0..3 {
            self.draw(stage, &view, size)?;
        }
        self.gpu.wait_idle()?;
        let started = Instant::now();
        for sample in 0..samples {
            pose(&mut stage.world.scene, sample)?;
            stage.world.share.first = sample == 0;
            stage.world.share.weight = 1.0 / samples as f32;
            stage.camera.jitter_px = jitter(u64::from(sample), 0.25);
            self.draw(stage, &view, size)?;
        }
        self.gpu.wait_idle()?;
        let took = started.elapsed();
        self.gpu.check().map_err(ZenithError::from)?;
        let pixels = self.read(&texture, size, row)?;
        Ok(Picture { size, pixels, took })
    }

    fn read(
        &self,
        texture: &wgpu::Texture,
        size: UVec2,
        row: u32,
    ) -> Result<Vec<Vec3>, StudioError> {
        let buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rays.readback"),
            size: u64::from(row) * u64::from(size.y),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(size.y),
                },
            },
            texture.size(),
        );
        self.gpu.queue.submit([encoder.finish()]);
        let (sender, receiver) = mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ignored = sender.send(result);
        });
        self.gpu.wait_idle()?;
        receiver
            .recv()
            .map_err(|_| StudioError::Readback)?
            .map_err(|_| StudioError::Readback)?;
        let mapped = buffer
            .get_mapped_range(..)
            .map_err(|_| StudioError::Readback)?;
        Ok(mapped
            .chunks(row as usize)
            .flat_map(|line| line[..size.x as usize * 16].as_chunks::<16>().0)
            .map(|texel| {
                let [r, g, b, _] = *texel.as_chunks::<4>().0 else {
                    return Vec3::ZERO;
                };
                Vec3::from([r, g, b].map(f32::from_le_bytes))
            })
            .collect())
    }
}
