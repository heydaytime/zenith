mod image;
mod jobs;

pub use image::{
    DecodeId, Decoded, ImageDest, ImageMime, ImageSize, ImageSource, ImageStats, LayerHandle,
    LayerRequest, LayerState,
};

use std::collections::HashMap;

use crate::Gpu;
use crate::pipeline::StillCompiling;
use crate::texture::memory::{MemoryCategory, TrackedTexture};
use crate::texture::{GpuTexture, MipChain, MipGenerator, full_mip_count};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AssetId {
    slot: u32,
    generation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureHandle(AssetId);

impl TextureHandle {
    pub fn id(self) -> AssetId {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BytesHandle(AssetId);

impl BytesHandle {
    pub fn id(self) -> AssetId {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorSpace {
    Srgb,
    Linear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fallback {
    White,
    Black,
    FlatNormal,
}

impl Fallback {
    const ALL: [Self; 3] = [Self::White, Self::Black, Self::FlatNormal];

    const fn rgba(self) -> [u8; 4] {
        match self {
            Self::White => [255, 255, 255, 255],
            Self::Black => [0, 0, 0, 255],
            Self::FlatNormal => [128, 128, 255, 255],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureOptions {
    pub color_space: ColorSpace,
    pub mips: bool,
    pub fallback: Fallback,
}

impl TextureOptions {
    pub const COLOR: Self = Self {
        color_space: ColorSpace::Srgb,
        mips: true,
        fallback: Fallback::White,
    };
    pub const DATA: Self = Self {
        color_space: ColorSpace::Linear,
        mips: true,
        fallback: Fallback::Black,
    };
    pub const NORMAL: Self = Self {
        color_space: ColorSpace::Linear,
        mips: true,
        fallback: Fallback::FlatNormal,
    };

    pub fn format(self) -> wgpu::TextureFormat {
        match self.color_space {
            ColorSpace::Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
            ColorSpace::Linear => wgpu::TextureFormat::Rgba8Unorm,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RequestKind {
    Bytes,
    Texture(TextureOptions),
}

impl RequestKind {
    const fn options(self) -> TextureOptions {
        match self {
            Self::Texture(options) => options,
            Self::Bytes => TextureOptions::DATA,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadState {
    Pending,
    Ready,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AssetError {
    #[error("failed to read `{path}`: {message}")]
    Io { path: String, message: String },
    #[error("failed to fetch `{path}`: HTTP {status}")]
    Http { path: String, status: u16 },
    #[error("failed to decode `{path}`: {message}")]
    Decode { path: String, message: String },
    #[error("`{path}` is not an image format this platform decodes")]
    UnsupportedFormat { path: String },
    #[error("this platform cannot block until assets load")]
    CannotBlock,
    #[error("the asset backend stopped")]
    Disconnected,
    #[error("`{label}`: `{mime}` is not an image type this platform decodes")]
    UnsupportedMime { label: String, mime: String },
    #[error("`{label}` cannot load into its target: {message}")]
    Target { label: String, message: String },
    #[error("the asset was released, by `release_texture` or with the scope that loaded it")]
    Released,
    #[error(transparent)]
    Compiling(#[from] StillCompiling),
}

static RELEASED: AssetError = AssetError::Released;

#[derive(Debug)]
pub enum AssetPayload {
    Bytes(Vec<u8>),
    Pixels {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    Texture(TrackedTexture),
}

#[derive(Debug)]
pub struct Completion {
    pub id: AssetId,
    pub result: Result<AssetPayload, AssetError>,
}

pub trait AssetBackend {
    fn request(&mut self, id: AssetId, path: &str, kind: RequestKind);

    fn poll(&mut self, gpu: &Gpu, completed: &mut Vec<Completion>);

    fn wait(&mut self, gpu: &Gpu, completed: &mut Vec<Completion>) -> Result<(), AssetError>;

    fn decode(&mut self, id: DecodeId, source: ImageSource);

    fn poll_decoded(&mut self, decoded: &mut Vec<Decoded>);

    fn wait_decoded(&mut self, decoded: &mut Vec<Decoded>) -> Result<(), AssetError>;

    fn upload_decoded(
        &mut self,
        gpu: &Gpu,
        id: DecodeId,
        dest: ImageDest<'_>,
    ) -> Result<(), AssetError>;

    fn discard_decoded(&mut self, id: DecodeId);
}

pub fn create_asset_texture(
    gpu: &Gpu,
    label: &str,
    width: u32,
    height: u32,
    options: TextureOptions,
) -> TrackedTexture {
    let mip_levels = if options.mips {
        full_mip_count(width, height)
    } else {
        1
    };
    let usage = wgpu::TextureUsages::TEXTURE_BINDING
        | wgpu::TextureUsages::COPY_DST
        | wgpu::TextureUsages::RENDER_ATTACHMENT;
    gpu.texture(
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: mip_levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: options.format(),
            usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        MemoryCategory::Textures,
    )
}

fn layer_target_problem(texture: &wgpu::Texture, layer: u32, origin: [u32; 2]) -> Option<String> {
    let format = texture.format();
    let needed = wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT;
    if !matches!(
        format,
        wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb
    ) {
        Some(format!(
            "its format {format:?} is not Rgba8Unorm or Rgba8UnormSrgb"
        ))
    } else if !texture.usage().contains(needed) {
        Some("it lacks COPY_DST and RENDER_ATTACHMENT usage".to_owned())
    } else if texture.dimension() != wgpu::TextureDimension::D2 {
        Some("it is not a 2D texture".to_owned())
    } else if layer >= texture.depth_or_array_layers() {
        Some(format!(
            "layer {layer} is outside its {} layers",
            texture.depth_or_array_layers()
        ))
    } else if origin[0] >= texture.width() || origin[1] >= texture.height() {
        Some(format!("origin {origin:?} is outside it"))
    } else {
        None
    }
}

#[derive(Debug)]
enum Slot {
    Pending,
    Texture {
        texture: TrackedTexture,
        view: wgpu::TextureView,
        mips: Option<MipChain>,
    },
    Bytes(Vec<u8>),
    Failed(AssetError),
}

#[derive(Debug)]
struct Entry {
    path: String,
    kind: RequestKind,
    slot: Slot,
    sequence: u64,
    decode: Option<DecodeId>,
}

#[derive(Debug, Default)]
struct Cell {
    generation: u32,
    entry: Option<Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssetScope {
    sequence: u64,
    images: u64,
}

#[derive(Debug)]
struct ColorMips {
    srgb: MipGenerator,
    linear: MipGenerator,
}

impl ColorMips {
    fn of(&self, options: TextureOptions) -> &MipGenerator {
        match options.color_space {
            ColorSpace::Srgb => &self.srgb,
            ColorSpace::Linear => &self.linear,
        }
    }
}

pub struct AssetServer {
    backend: Box<dyn AssetBackend>,
    cells: Vec<Cell>,
    free: Vec<u32>,
    sequence: u64,
    lookup: HashMap<(String, RequestKind), AssetId>,
    fallbacks: [GpuTexture; Fallback::ALL.len()],
    mips: ColorMips,
    completed: Vec<Completion>,
    pending: usize,
    revision: u64,
    images: jobs::Images,
    uploads_left: u32,
    rewritten: Vec<AssetId>,
}

impl std::fmt::Debug for AssetServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssetServer")
            .field("cells", &self.cells.len())
            .field("free", &self.free.len())
            .field("pending", &self.pending)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl AssetServer {
    pub fn new(gpu: &Gpu, backend: Box<dyn AssetBackend>) -> Self {
        Self {
            backend,
            cells: Vec::new(),
            free: Vec::new(),
            sequence: 0,
            lookup: HashMap::new(),
            fallbacks: Fallback::ALL.map(|fallback| {
                GpuTexture::solid(
                    gpu,
                    "zenith.asset_fallback",
                    wgpu::TextureFormat::Rgba8Unorm,
                    fallback.rgba(),
                )
            }),
            mips: ColorMips {
                srgb: MipGenerator::new(gpu, TextureOptions::COLOR.format()),
                linear: MipGenerator::new(gpu, TextureOptions::DATA.format()),
            },
            completed: Vec::with_capacity(16),
            pending: 0,
            revision: 0,
            images: jobs::Images::default(),
            uploads_left: 0,
            rewritten: Vec::new(),
        }
    }

    fn insert(&mut self, path: &str, kind: RequestKind) -> AssetId {
        self.sequence += 1;
        let entry = Entry {
            path: path.to_owned(),
            kind,
            slot: Slot::Pending,
            sequence: self.sequence,
            decode: None,
        };
        let slot = self.free.pop().unwrap_or_else(|| {
            self.cells.push(Cell::default());
            (self.cells.len() - 1) as u32
        });
        let cell = &mut self.cells[slot as usize];
        cell.entry = Some(entry);
        self.pending += 1;
        AssetId {
            slot,
            generation: cell.generation,
        }
    }

    fn request(&mut self, path: &str, kind: RequestKind) -> AssetId {
        let key = (path.to_owned(), kind);
        if let Some(id) = self.lookup.get(&key) {
            return *id;
        }
        let id = self.insert(path, kind);
        self.lookup.insert(key, id);
        self.backend.request(id, path, kind);
        id
    }

    fn free(&mut self, id: AssetId) {
        let Some(cell) = self
            .cells
            .get_mut(id.slot as usize)
            .filter(|cell| cell.generation == id.generation)
        else {
            return;
        };
        let Some(entry) = cell.entry.take() else {
            return;
        };
        cell.generation = cell.generation.wrapping_add(1);
        self.free.push(id.slot);
        if matches!(entry.slot, Slot::Pending) {
            self.pending -= 1;
        }
        if let Some(decode) = entry.decode {
            self.images.release(decode, self.backend.as_mut());
        }
        let key = (entry.path, entry.kind);
        if self.lookup.get(&key) == Some(&id) {
            self.lookup.remove(&key);
        }
        self.revision += 1;
    }

    pub fn begin_scope(&mut self) -> AssetScope {
        self.lookup.clear();
        AssetScope {
            sequence: self.sequence,
            images: self.images.sequence(),
        }
    }

    pub fn release_before(&mut self, scope: AssetScope) {
        self.images
            .release_through(scope.images, self.backend.as_mut());
        for slot in 0..self.cells.len() as u32 {
            let cell = &self.cells[slot as usize];
            if cell
                .entry
                .as_ref()
                .is_some_and(|entry| entry.sequence <= scope.sequence)
            {
                let generation = cell.generation;
                self.free(AssetId { slot, generation });
            }
        }
        self.revision += 1;
    }

    pub fn slot_count(&self) -> usize {
        self.cells.len()
    }

    pub fn load_texture(&mut self, path: &str, options: TextureOptions) -> TextureHandle {
        TextureHandle(self.request(path, RequestKind::Texture(options)))
    }

    pub fn release_texture(&mut self, handle: TextureHandle) {
        self.free(handle.0);
    }

    pub fn load_bytes(&mut self, path: &str) -> BytesHandle {
        BytesHandle(self.request(path, RequestKind::Bytes))
    }

    pub fn load_texture_bytes(
        &mut self,
        label: &str,
        bytes: Vec<u8>,
        mime: &str,
        options: TextureOptions,
    ) -> TextureHandle {
        let id = self.insert(label, RequestKind::Texture(options));
        let Some(parsed) = ImageMime::parse(mime) else {
            self.completed.push(Completion {
                id,
                result: Err(AssetError::UnsupportedMime {
                    label: label.to_owned(),
                    mime: mime.to_owned(),
                }),
            });
            return TextureHandle(id);
        };
        let source = ImageSource::Bytes {
            label: label.to_owned(),
            bytes,
            mime: parsed,
        };
        let decode = self.images.submit(
            source,
            jobs::Target::Texture { entry: id, options },
            i32::MAX,
        );
        if let Some(entry) = live_entry(&mut self.cells, id) {
            entry.decode = Some(decode);
        }
        self.images.pump(self.backend.as_mut());
        TextureHandle(id)
    }

    pub fn load_layer(&mut self, request: LayerRequest<'_>) -> LayerHandle {
        let LayerRequest {
            source,
            texture,
            layer,
            origin,
            priority,
        } = request;
        let problem = layer_target_problem(texture, layer, origin);
        let label = problem.as_ref().map(|_| source.label().to_owned());
        let id = self.images.submit(
            source,
            jobs::Target::Layer {
                texture: texture.clone(),
                layer,
                origin,
            },
            priority,
        );
        if let (Some(message), Some(label)) = (problem, label) {
            self.images
                .fail_now(id, AssetError::Target { label, message });
        } else {
            self.images.pump(self.backend.as_mut());
        }
        LayerHandle(id)
    }

    pub fn layer_state(&self, handle: LayerHandle) -> Option<LayerState> {
        self.images.state(handle.0)
    }

    pub fn layer_error(&self, handle: LayerHandle) -> Option<&AssetError> {
        self.images.error(handle.0)
    }

    pub fn set_layer_priority(&mut self, handle: LayerHandle, priority: i32) {
        self.images.set_priority(handle.0, priority);
    }

    pub fn cancel_layer(&mut self, handle: LayerHandle) -> bool {
        self.images.cancel(handle.0)
    }

    pub fn release_layer(&mut self, handle: LayerHandle) {
        self.images.release(handle.0, self.backend.as_mut());
    }

    pub fn image_stats(&self) -> ImageStats {
        self.images.stats()
    }

    pub fn pending(&self) -> usize {
        self.pending
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn live(&self, id: AssetId) -> Option<&Entry> {
        self.cells
            .get(id.slot as usize)
            .filter(|cell| cell.generation == id.generation)
            .and_then(|cell| cell.entry.as_ref())
    }

    fn state(&self, id: AssetId) -> LoadState {
        match self.live(id).map(|entry| &entry.slot) {
            Some(Slot::Pending) => LoadState::Pending,
            Some(Slot::Failed(_)) | None => LoadState::Failed,
            Some(Slot::Texture { .. } | Slot::Bytes(_)) => LoadState::Ready,
        }
    }

    pub fn texture_state(&self, handle: TextureHandle) -> LoadState {
        self.state(handle.0)
    }

    pub fn bytes_state(&self, handle: BytesHandle) -> LoadState {
        self.state(handle.0)
    }

    pub fn texture(&self, handle: TextureHandle) -> &wgpu::TextureView {
        match self.live(handle.0).map(|entry| (&entry.slot, entry.kind)) {
            Some((Slot::Texture { view, .. }, _)) => view,
            Some((_, RequestKind::Texture(options))) => &self.fallback(options.fallback).view,
            Some((_, RequestKind::Bytes)) | None => &self.fallback(Fallback::Black).view,
        }
    }

    pub fn fallback(&self, fallback: Fallback) -> &GpuTexture {
        &self.fallbacks[fallback as usize]
    }

    pub fn rewrite_texture<T>(
        &mut self,
        gpu: &Gpu,
        handle: TextureHandle,
        write: impl FnOnce(&wgpu::Texture) -> T,
    ) -> Result<Option<T>, AssetError> {
        let id = handle.0;
        let Some(entry) = live_entry(&mut self.cells, id) else {
            return Err(AssetError::Released);
        };
        let (texture, mips) = match &mut entry.slot {
            Slot::Texture { texture, mips, .. } => (texture, mips),
            Slot::Failed(error) => return Err(error.clone()),
            Slot::Pending | Slot::Bytes(_) => return Ok(None),
        };
        if mips.is_none() {
            *mips = Some(self.mips.of(entry.kind.options()).chain(gpu, texture));
            let key = (entry.path.clone(), entry.kind);
            if self.lookup.get(&key) == Some(&id) {
                self.lookup.remove(&key);
            }
        }
        let written = write(texture);
        if !self.rewritten.contains(&id) {
            self.rewritten.push(id);
        }
        Ok(Some(written))
    }

    fn encode_rewritten_mips(
        &mut self,
        gpu: &Gpu,
        encoder: &mut Option<wgpu::CommandEncoder>,
    ) -> Result<(), StillCompiling> {
        for &id in &self.rewritten {
            if let Some(Slot::Texture {
                mips: Some(mips), ..
            }) = self.live(id).map(|entry| &entry.slot)
            {
                mips.encode(mip_encoder(gpu, encoder))?;
            }
        }
        self.rewritten.clear();
        Ok(())
    }

    pub fn bytes(&self, handle: BytesHandle) -> Option<&[u8]> {
        match &self.live(handle.0)?.slot {
            Slot::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub fn error(&self, id: AssetId) -> Option<&AssetError> {
        match self.live(id).map(|entry| &entry.slot) {
            Some(Slot::Failed(error)) => Some(error),
            Some(_) => None,
            None => Some(&RELEASED),
        }
    }

    pub fn path(&self, id: AssetId) -> Option<&str> {
        self.live(id).map(|entry| entry.path.as_str())
    }

    pub fn poll(&mut self, gpu: &Gpu) -> Result<(), AssetError> {
        let mut encoder = None;
        self.encode_rewritten_mips(gpu, &mut encoder)?;
        let polled = self.poll_loads(gpu, &mut encoder);
        submit(gpu, encoder);
        polled
    }

    fn poll_loads(
        &mut self,
        gpu: &Gpu,
        encoder: &mut Option<wgpu::CommandEncoder>,
    ) -> Result<(), AssetError> {
        self.uploads_left = self.images.limits().max_uploads_per_frame;
        if self.pending == 0 && !self.images.busy() {
            return Ok(());
        }
        self.backend.poll(gpu, &mut self.completed);
        if self.images.busy() {
            let mut arrivals = std::mem::take(&mut self.images.arrivals);
            self.backend.poll_decoded(&mut arrivals);
            self.land_images(&mut arrivals);
            self.images.arrivals = arrivals;
            self.upload_images(gpu, true);
            self.images.pump(self.backend.as_mut());
        }
        self.finish_completed(gpu, encoder)
    }

    pub fn block_until_ready(&mut self, gpu: &Gpu) -> Result<(), AssetError> {
        let mut encoder = None;
        self.encode_rewritten_mips(gpu, &mut encoder)?;
        let waited = self.wait_loads(gpu, &mut encoder);
        submit(gpu, encoder);
        waited
    }

    fn wait_loads(
        &mut self,
        gpu: &Gpu,
        encoder: &mut Option<wgpu::CommandEncoder>,
    ) -> Result<(), AssetError> {
        if self.pending == 0 && !self.images.busy() {
            return Ok(());
        }
        while self.images.busy() {
            let before = self.images.stats();
            self.images.pump(self.backend.as_mut());
            let mut arrivals = std::mem::take(&mut self.images.arrivals);
            let waited = self.backend.wait_decoded(&mut arrivals);
            self.land_images(&mut arrivals);
            self.images.arrivals = arrivals;
            waited?;
            self.upload_images(gpu, false);
            if self.images.stats() == before {
                return Err(AssetError::Disconnected);
            }
        }
        self.backend.wait(gpu, &mut self.completed)?;
        self.finish_completed(gpu, encoder)
    }

    fn land_images(&mut self, arrivals: &mut Vec<Decoded>) {
        for decoded in arrivals.drain(..) {
            if let Some((id, error)) = self.images.land(decoded) {
                self.completed.push(Completion {
                    id,
                    result: Err(error),
                });
            }
        }
    }

    fn upload_images(&mut self, gpu: &Gpu, capped: bool) {
        loop {
            if capped && self.uploads_left == 0 {
                return;
            }
            let Some(landing) = self.images.next_landing() else {
                return;
            };
            self.uploads_left = self.uploads_left.saturating_sub(1);
            let result = match &landing.target {
                jobs::Target::Layer {
                    texture,
                    layer,
                    origin,
                } => {
                    let fits = origin[0] + landing.size.width <= texture.width()
                        && origin[1] + landing.size.height <= texture.height();
                    if fits {
                        self.backend.upload_decoded(
                            gpu,
                            landing.id,
                            ImageDest {
                                texture,
                                layer: *layer,
                                origin: *origin,
                            },
                        )
                    } else {
                        self.backend.discard_decoded(landing.id);
                        Err(AssetError::Target {
                            label: landing.label.clone(),
                            message: format!(
                                "a {}x{} image at {:?} overflows the {}x{} texture",
                                landing.size.width,
                                landing.size.height,
                                origin,
                                texture.width(),
                                texture.height()
                            ),
                        })
                    }
                }
                jobs::Target::Texture { entry, options } => {
                    let texture = create_asset_texture(
                        gpu,
                        &landing.label,
                        landing.size.width,
                        landing.size.height,
                        *options,
                    );
                    let uploaded = self.backend.upload_decoded(
                        gpu,
                        landing.id,
                        ImageDest {
                            texture: &texture,
                            layer: 0,
                            origin: [0, 0],
                        },
                    );
                    self.completed.push(Completion {
                        id: *entry,
                        result: uploaded.clone().map(|()| AssetPayload::Texture(texture)),
                    });
                    uploaded
                }
            };
            self.images.finish(&landing, result);
        }
    }

    fn finish_completed(
        &mut self,
        gpu: &Gpu,
        encoder: &mut Option<wgpu::CommandEncoder>,
    ) -> Result<(), AssetError> {
        let mut first_error = None;
        let mut completed = std::mem::take(&mut self.completed);
        for completion in completed.drain(..) {
            let Some(entry) = live_entry(&mut self.cells, completion.id) else {
                continue;
            };
            entry.slot = match completion.result {
                Ok(payload) => upload(gpu, &self.mips, encoder, &entry.path, entry.kind, payload),
                Err(error) => Err(error),
            }
            .unwrap_or_else(|error| {
                first_error.get_or_insert_with(|| error.clone());
                Slot::Failed(error)
            });
            entry.decode = None;
            self.pending -= 1;
            self.revision += 1;
        }
        self.completed = completed;
        first_error.map_or(Ok(()), Err)
    }
}

fn live_entry(cells: &mut [Cell], id: AssetId) -> Option<&mut Entry> {
    cells
        .get_mut(id.slot as usize)
        .filter(|cell| cell.generation == id.generation)
        .and_then(|cell| cell.entry.as_mut())
}

fn mip_encoder<'a>(
    gpu: &Gpu,
    encoder: &'a mut Option<wgpu::CommandEncoder>,
) -> &'a mut wgpu::CommandEncoder {
    encoder.get_or_insert_with(|| {
        gpu.device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("zenith.asset_mips"),
            })
    })
}

fn submit(gpu: &Gpu, encoder: Option<wgpu::CommandEncoder>) {
    if let Some(encoder) = encoder {
        gpu.queue.submit(std::iter::once(encoder.finish()));
    }
}

fn upload(
    gpu: &Gpu,
    mips: &ColorMips,
    encoder: &mut Option<wgpu::CommandEncoder>,
    path: &str,
    kind: RequestKind,
    payload: AssetPayload,
) -> Result<Slot, AssetError> {
    let options = kind.options();
    let texture = match payload {
        AssetPayload::Bytes(bytes) => return Ok(Slot::Bytes(bytes)),
        AssetPayload::Texture(texture) => texture,
        AssetPayload::Pixels {
            width,
            height,
            rgba,
        } => {
            let texture = create_asset_texture(gpu, path, width, height, options);
            gpu.queue.write_texture(
                texture.as_image_copy(),
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                texture.size(),
            );
            texture
        }
    };
    if texture.mip_level_count() > 1 {
        mips.of(options)
            .generate(gpu, mip_encoder(gpu, encoder), &texture)?;
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Ok(Slot::Texture {
        texture,
        view,
        mips: None,
    })
}
