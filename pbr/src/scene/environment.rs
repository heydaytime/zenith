use std::ops::Range;

use zenith_core::assets::{AssetError, AssetServer, BytesHandle, LoadState};
use zenith_core::texture::full_mip_count;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer, TrackedTexture};
use zenith_core::{Gpu, wgpu};

use crate::error::PbrError;
use crate::hdr::{HdrDecoder, HdrImage};

pub const CUBE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const SOURCE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Uint;
pub const DFG_SIZE: u32 = 128;
pub const SPECULAR_MIPS: u32 = 6;
pub const SH_MIP_SIZE: u32 = 32;

#[derive(Debug)]
enum Loading {
    Idle,
    Waiting {
        path: String,
        handle: BytesHandle,
    },
    Decoding {
        path: String,
        handle: BytesHandle,
        decoder: HdrDecoder,
        texture: TrackedTexture,
    },
}

#[derive(Debug)]
pub struct SourceImage {
    pub texture: TrackedTexture,
    pub view: wgpu::TextureView,
}

#[derive(Debug)]
pub struct EnvironmentMaps {
    pub size: u32,
    pub radiance_mips: u32,
    pub radiance: TrackedTexture,
    pub specular: TrackedTexture,
    pub dfg: TrackedTexture,
    pub sh: TrackedBuffer,
    pub radiance_cube: wgpu::TextureView,
    pub specular_cube: wgpu::TextureView,
    pub dfg_view: wgpu::TextureView,
    source: Option<SourceImage>,
    revision: u64,
    loading: Loading,
    pub rows_per_frame: u32,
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
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        MemoryCategory::Textures,
    )
}

pub fn cube_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("pbr.cube"),
        dimension: Some(wgpu::TextureViewDimension::Cube),
        ..Default::default()
    })
}

pub fn layers_view(texture: &wgpu::Texture, mip: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("pbr.cube_mip"),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        base_mip_level: mip,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

impl EnvironmentMaps {
    pub(crate) fn new(gpu: &Gpu, size: u32) -> Self {
        let size = size.max(SH_MIP_SIZE);
        let radiance_mips = full_mip_count(size, size);
        let radiance = cube(gpu, "pbr.radiance", size, radiance_mips);
        let specular = cube(gpu, "pbr.specular", size, SPECULAR_MIPS.min(radiance_mips));
        let dfg = gpu.texture(
            &wgpu::TextureDescriptor {
                label: Some("pbr.dfg"),
                size: wgpu::Extent3d {
                    width: DFG_SIZE,
                    height: DFG_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: CUBE_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            MemoryCategory::Textures,
        );
        Self {
            size,
            radiance_mips,
            radiance_cube: cube_view(&radiance),
            specular_cube: cube_view(&specular),
            dfg_view: dfg.create_view(&wgpu::TextureViewDescriptor::default()),
            radiance,
            specular,
            dfg,
            sh: gpu.buffer(
                "pbr.sh",
                9 * 16,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                MemoryCategory::Buffers,
            ),
            source: None,
            revision: 0,
            loading: Loading::Idle,
            rows_per_frame: 128,
        }
    }

    pub fn specular_mips(&self) -> u32 {
        self.specular.mip_level_count()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn source(&self) -> Option<&SourceImage> {
        self.source.as_ref()
    }

    pub fn loading(&self) -> bool {
        !matches!(self.loading, Loading::Idle)
    }

    pub(crate) fn load(&mut self, assets: &mut AssetServer, path: &str) {
        self.loading = Loading::Waiting {
            path: path.to_owned(),
            handle: assets.load_bytes(path),
        };
    }

    pub(crate) fn set(&mut self, gpu: &Gpu, image: &HdrImage) {
        let texture = source_texture(gpu, image.width, image.height);
        write_rows(gpu, &texture, &image.rgbe, 0..image.height);
        self.finish(texture);
    }

    fn finish(&mut self, texture: TrackedTexture) {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.source = Some(SourceImage { texture, view });
        self.revision += 1;
        self.loading = Loading::Idle;
    }

    pub(crate) fn advance(&mut self, gpu: &Gpu, assets: &AssetServer) -> Result<(), PbrError> {
        match &mut self.loading {
            Loading::Idle => Ok(()),
            Loading::Waiting { path, handle } => match assets.bytes_state(*handle) {
                LoadState::Pending => Ok(()),
                LoadState::Failed => Err(failed(assets, path, *handle)),
                LoadState::Ready => {
                    let (path, handle) = (std::mem::take(path), *handle);
                    let bytes = loaded_bytes(assets, &path, handle)?;
                    let decoder =
                        HdrDecoder::new(bytes).map_err(|source| PbrError::Environment {
                            path: path.clone(),
                            source,
                        })?;
                    let texture = source_texture(gpu, decoder.width(), decoder.height());
                    self.loading = Loading::Decoding {
                        path,
                        handle,
                        decoder,
                        texture,
                    };
                    self.advance(gpu, assets)
                }
            },
            Loading::Decoding {
                path,
                handle,
                decoder,
                texture,
            } => {
                let bytes = loaded_bytes(assets, path, *handle)?;
                let rows = decoder
                    .decode_rows(bytes, self.rows_per_frame)
                    .map_err(|source| PbrError::Environment {
                        path: path.clone(),
                        source,
                    })?;
                write_rows(gpu, texture, decoder.rows(rows.clone()), rows);
                if decoder.finished() {
                    let Loading::Decoding { texture, .. } =
                        std::mem::replace(&mut self.loading, Loading::Idle)
                    else {
                        return Ok(());
                    };
                    self.finish(texture);
                }
                Ok(())
            }
        }
    }
}

fn failed(assets: &AssetServer, path: &str, handle: BytesHandle) -> PbrError {
    PbrError::EnvironmentAsset {
        path: path.to_owned(),
        source: assets
            .error(handle.id())
            .cloned()
            .unwrap_or(AssetError::Disconnected),
    }
}

fn loaded_bytes<'a>(
    assets: &'a AssetServer,
    path: &str,
    handle: BytesHandle,
) -> Result<&'a [u8], PbrError> {
    assets
        .bytes(handle)
        .ok_or_else(|| PbrError::EnvironmentAsset {
            path: path.to_owned(),
            source: AssetError::Disconnected,
        })
}

fn write_rows(gpu: &Gpu, texture: &wgpu::Texture, rgbe: &[u8], rows: Range<u32>) {
    let height = rows.end - rows.start;
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 0,
                y: rows.start,
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        rgbe,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(texture.width() * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width: texture.width(),
            height,
            depth_or_array_layers: 1,
        },
    );
}

fn source_texture(gpu: &Gpu, width: u32, height: u32) -> TrackedTexture {
    gpu.texture(
        &wgpu::TextureDescriptor {
            label: Some("pbr.environment_source"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SOURCE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        MemoryCategory::Textures,
    )
}
