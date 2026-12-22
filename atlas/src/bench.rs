use zenith_core::assets::{AssetServer, BytesHandle, LoadState};
use zenith_core::texture::memory::{MemoryCategory, TrackedTexture};
use zenith_core::{Gpu, ZenithError, wgpu};
use zenith_stream::{PageCodec, PageDecoder, PageGeometry, StreamError};

pub const PAGE_ROOT: &str = "cache/earth-ktx2";

const LAYERS: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BenchRequest {
    pub level_width: u32,
    pub row: u32,
    pub col: u32,
    pub rows: u32,
    pub cols: u32,
    pub rounds: u32,
}

#[derive(Debug)]
struct Run {
    codec: PageCodec,
    texture: TrackedTexture,
    files: Vec<(String, BytesHandle)>,
    decoder: PageDecoder,
    rounds: u32,
    done: u32,
}

#[derive(Debug)]
pub struct PageBench {
    request: Option<BenchRequest>,
    run: Option<Run>,
    report: [f64; 5],
}

impl Default for PageBench {
    fn default() -> Self {
        Self {
            request: None,
            run: None,
            report: [-1.0, 0.0, 0.0, 0.0, 0.0],
        }
    }
}

impl PageBench {
    pub fn request(&mut self, request: BenchRequest) {
        self.request = Some(request);
    }

    pub fn update(
        &mut self,
        gpu: &Gpu,
        assets: &mut AssetServer,
        geometry: PageGeometry,
    ) -> Result<(), ZenithError> {
        if let Some(request) = self.request.take() {
            self.run = Some(start(gpu, assets, geometry, request)?);
        }
        let Some(run) = &mut self.run else {
            return Ok(());
        };
        let total = run.files.len() as u32 * run.rounds;
        let (count, bytes) = ready(run, assets)?;
        self.report = [
            match run.codec {
                PageCodec::Bc7 => 0.0,
                PageCodec::Astc => 1.0,
                PageCodec::Etc2 => 2.0,
            },
            count as f64,
            f64::from(run.done),
            f64::from(total),
            bytes as f64,
        ];
        if run.done >= total || count < run.files.len() {
            return Ok(());
        }
        let (path, handle) = &run.files[(run.done as usize) % run.files.len()];
        let bytes = assets.bytes(*handle).ok_or_else(|| StreamError::Page {
            path: path.clone(),
            message: "the loaded bytes are gone".to_owned(),
        })?;
        run.decoder.decode(path, bytes, run.codec, geometry)?;
        run.decoder
            .upload(&gpu.queue, &run.texture, run.done % LAYERS, run.codec);
        run.done += 1;
        Ok(())
    }

    pub fn report(&self) -> [f64; 5] {
        self.report
    }
}

fn start(
    gpu: &Gpu,
    assets: &mut AssetServer,
    geometry: PageGeometry,
    request: BenchRequest,
) -> Result<Run, ZenithError> {
    let codec = PageCodec::pick(gpu.features()).ok_or_else(|| StreamError::Page {
        path: PAGE_ROOT.to_owned(),
        message: "the device grants no BC, ASTC or ETC2 texture compression".to_owned(),
    })?;
    let page = geometry.page_px();
    let texture = gpu.texture(
        &wgpu::TextureDescriptor {
            label: Some("zenith-atlas page bench"),
            size: wgpu::Extent3d {
                width: page,
                height: page,
                depth_or_array_layers: LAYERS,
            },
            mip_level_count: geometry.mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: codec.format(),
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        MemoryCategory::Textures,
    );
    let mut files = Vec::new();
    for row in request.row..request.row + request.rows {
        for col in request.col..request.col + request.cols {
            let path = format!(
                "{PAGE_ROOT}/{}/{}/{row}-{col}.ktx2",
                codec.name(),
                request.level_width
            );
            let handle = assets.load_bytes(&path);
            files.push((path, handle));
        }
    }
    Ok(Run {
        codec,
        texture,
        files,
        decoder: PageDecoder::default(),
        rounds: request.rounds.max(1),
        done: 0,
    })
}

fn ready(run: &Run, assets: &AssetServer) -> Result<(usize, u64), ZenithError> {
    let mut count = 0;
    let mut bytes = 0;
    for (path, handle) in &run.files {
        match assets.bytes_state(*handle) {
            LoadState::Pending => {}
            LoadState::Ready => {
                count += 1;
                bytes += assets.bytes(*handle).map_or(0, |bytes| bytes.len() as u64);
            }
            LoadState::Failed => {
                return Err(StreamError::Load {
                    path: path.clone(),
                    error: assets.error(handle.id()).cloned(),
                }
                .into());
            }
        }
    }
    Ok((count, bytes))
}
