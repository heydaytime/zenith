use zenith_core::assets::{
    AssetError, AssetServer, ColorSpace, ImageSource, LayerHandle, LayerRequest, LayerState,
};
use zenith_core::glam::Vec2;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer, TrackedTexture};
use zenith_core::texture::{MipChain, MipGenerator};
use zenith_core::{Gpu, wgpu};

use crate::StreamError;
use crate::budget::{self, BudgetPlan, PageGeometry, UNIFORM_BYTES};
use crate::cache::{Arrival, Cache, CacheLimits, CacheStats, LoadStatus, TileLoader};
use crate::finalize::{self, Finisher, NEIGHBORS};
use crate::pyramid::{Pyramid, TileId};

const CHUNK: &str = include_str!("vt.wgsl");
const FLAG_BLEND: u32 = 1;
const FLAG_DEBUG: u32 = 2;
const BASE_BUILD_FRAMES: u32 = 8;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct VtUniform {
    coarse_tiles: [f32; 2],
    tile_px: f32,
    border: f32,
    page_px: f32,
    levels: f32,
    mips: f32,
    flags: u32,
    base_size: [f32; 2],
    blend_start: f32,
    pad: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VtConfig {
    pub pyramid: Pyramid,
    pub geometry: PageGeometry,
    pub color_space: ColorSpace,
    pub budget: u64,
    pub limits: CacheLimits,
}

impl VtConfig {
    pub fn new(pyramid: Pyramid, budget: u64) -> Result<Self, StreamError> {
        let geometry = PageGeometry::new(pyramid.tile_px(), 4, 3)?;
        Ok(Self {
            pyramid,
            geometry,
            color_space: ColorSpace::Srgb,
            budget,
            limits: CacheLimits::default(),
        })
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        match self.color_space {
            ColorSpace::Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
            ColorSpace::Linear => wgpu::TextureFormat::Rgba8Unorm,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VtStats {
    pub cache: CacheStats,
    pub budget: u64,
    pub gpu_bytes: u64,
    pub page_bytes: u64,
    pub resident_bytes: u64,
    pub base_tiles: u32,
    pub base_total: u32,
    pub base_lost: u32,
    pub base_builds: u32,
}

#[derive(Debug)]
struct Fixed {
    base: TrackedTexture,
    scratch: TrackedTexture,
    table: TrackedTexture,
    uniform: TrackedBuffer,
    scratch_group: wgpu::BindGroup,
}

#[derive(Debug)]
struct Pool {
    plan: BudgetPlan,
    texture: TrackedTexture,
    group: wgpu::BindGroup,
}

#[derive(Debug)]
pub struct VirtualTexture {
    config: VtConfig,
    plan: BudgetPlan,
    max_layers: u32,
    layout: wgpu::BindGroupLayout,
    page_sampler: wgpu::Sampler,
    base_sampler: wgpu::Sampler,
    finisher: Finisher,
    base_mips: MipChain,
    fixed: Fixed,
    pool: Option<Pool>,
    cache: Cache<LayerHandle>,
    baked: Vec<bool>,
    baked_count: u32,
    unbuilt: u32,
    since_build: u32,
    base_builds: u32,
    uniform: VtUniform,
    uniform_dirty: bool,
}

struct AssetLoader<'a> {
    assets: &'a mut AssetServer,
    pool: &'a wgpu::Texture,
    pyramid: &'a Pyramid,
    border: u32,
}

impl TileLoader for AssetLoader<'_> {
    type Handle = LayerHandle;

    fn start(&mut self, tile: TileId, page: u32, rank: i32) -> LayerHandle {
        self.assets.load_layer(LayerRequest {
            source: ImageSource::Path(self.pyramid.path(tile)),
            texture: self.pool,
            layer: page,
            origin: [self.border; 2],
            priority: rank,
        })
    }

    fn status(&self, handle: LayerHandle) -> LoadStatus {
        match self.assets.layer_state(handle) {
            Some(LayerState::Queued) => LoadStatus::Waiting,
            Some(LayerState::Decoding | LayerState::Decoded) => LoadStatus::Started,
            Some(LayerState::Ready) => LoadStatus::Ready,
            Some(LayerState::Failed) => match self.assets.layer_error(handle) {
                Some(AssetError::Target { .. } | AssetError::Disconnected) => LoadStatus::Fatal,
                _ => LoadStatus::Failed,
            },
            Some(LayerState::Cancelled) | None => LoadStatus::Failed,
        }
    }

    fn set_rank(&mut self, handle: LayerHandle, rank: i32) {
        self.assets.set_layer_priority(handle, rank);
    }

    fn cancel(&mut self, handle: LayerHandle) -> bool {
        self.assets.cancel_layer(handle)
    }

    fn release(&mut self, handle: LayerHandle) {
        self.assets.release_layer(handle);
    }
}

fn bind_group_layout(gpu: &Gpu) -> wgpu::BindGroupLayout {
    let visibility =
        wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE;
    let texture = |binding, sample_type, view_dimension| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        },
        count: None,
    };
    let sampler = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    };
    let float = wgpu::TextureSampleType::Float { filterable: true };
    gpu.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stream.vt"),
            entries: &[
                texture(0, float, wgpu::TextureViewDimension::D2Array),
                texture(
                    1,
                    wgpu::TextureSampleType::Uint,
                    wgpu::TextureViewDimension::D2,
                ),
                texture(2, float, wgpu::TextureViewDimension::D2),
                sampler(3),
                sampler(4),
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES),
                    },
                    count: None,
                },
            ],
        })
}

fn sampler(gpu: &Gpu, label: &str, wrap_u: wgpu::AddressMode) -> wgpu::Sampler {
    gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u: wrap_u,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    })
}

impl VirtualTexture {
    pub fn wgsl(group: u32) -> String {
        CHUNK.replace("VT_GROUP", &group.to_string())
    }

    pub fn new(gpu: &Gpu, config: VtConfig) -> Result<Self, StreamError> {
        let max_layers = gpu.limits().max_texture_array_layers;
        let plan = budget::plan(
            &config.pyramid,
            config.geometry,
            config.format(),
            config.budget,
            max_layers,
        )?;
        let layout = bind_group_layout(gpu);
        let page_sampler = sampler(gpu, "stream.pages", wgpu::AddressMode::ClampToEdge);
        let wrap = if config.pyramid.wraps_x() {
            wgpu::AddressMode::Repeat
        } else {
            wgpu::AddressMode::ClampToEdge
        };
        let base_sampler = sampler(gpu, "stream.base", wrap);
        let finisher = Finisher::new(gpu, config.geometry, config.format());
        let made = budget::descriptors(&config.pyramid, config.geometry, config.format());
        let scratch = gpu.texture(&made.scratch, MemoryCategory::Textures);
        let base = gpu.texture(&made.base, MemoryCategory::Textures);
        let base_mips = MipGenerator::new(gpu, config.format()).chain(gpu, &base);
        let fixed = Fixed {
            base,
            table: gpu.texture(&made.table, MemoryCategory::Textures),
            uniform: gpu.buffer(
                "stream.vt",
                UNIFORM_BYTES,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                MemoryCategory::Buffers,
            ),
            scratch_group: finisher.scratch_group(gpu, &scratch),
            scratch,
        };
        let coarse = config.pyramid.level_range(0).len();
        let cache = Cache::new(&config.pyramid, 0, config.limits);
        let (base_width, base_height) = budget::base_size(&config.pyramid, config.geometry);
        let geometry = config.geometry;
        let uniform = VtUniform {
            coarse_tiles: [config.pyramid.cols(0) as f32, config.pyramid.rows(0) as f32],
            tile_px: geometry.tile_px as f32,
            border: geometry.border as f32,
            page_px: geometry.page_px() as f32,
            levels: config.pyramid.levels() as f32,
            mips: geometry.mips as f32,
            flags: 0,
            base_size: [base_width as f32, base_height as f32],
            blend_start: 0.6,
            pad: 0.0,
        };
        Ok(Self {
            config,
            plan,
            max_layers,
            layout,
            page_sampler,
            base_sampler,
            finisher,
            base_mips,
            fixed,
            pool: None,
            cache,
            baked: vec![false; coarse],
            baked_count: 0,
            unbuilt: 0,
            since_build: BASE_BUILD_FRAMES,
            base_builds: 0,
            uniform,
            uniform_dirty: true,
        })
    }

    fn make_pool(&self, gpu: &Gpu) -> Pool {
        let descriptor =
            budget::pool_descriptor(self.config.geometry, self.config.format(), self.plan.pages);
        let texture = gpu.texture(&descriptor, MemoryCategory::Textures);
        let pool_view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("stream.pages"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let table_view = self
            .fixed
            .table
            .create_view(&wgpu::TextureViewDescriptor::default());
        let base_view = self
            .fixed
            .base
            .create_view(&wgpu::TextureViewDescriptor::default());
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stream.vt"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&pool_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&table_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&base_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.page_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.base_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: self.fixed.uniform.as_entire_binding(),
                },
            ],
        });
        Pool {
            plan: self.plan,
            texture,
            group,
        }
    }

    pub fn config(&self) -> &VtConfig {
        &self.config
    }

    pub fn pyramid(&self) -> &Pyramid {
        &self.config.pyramid
    }

    pub fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.layout
    }

    pub fn bind_group(&self) -> Option<&wgpu::BindGroup> {
        self.pool.as_ref().map(|pool| &pool.group)
    }

    pub fn resolved(&self, tile: TileId) -> Option<(u32, u32)> {
        self.cache.table().resolved(tile)
    }

    pub fn lost(&self, tile: TileId) -> bool {
        self.cache.is_lost(tile)
    }

    pub fn arrivals(&self) -> &[Arrival] {
        self.cache.arrived()
    }

    pub fn stats(&self) -> VtStats {
        let cache = self.cache.stats();
        let plan = self.plan;
        let pool_bytes = self
            .pool
            .as_ref()
            .map_or(0, |pool| pool.plan.page_bytes * u64::from(pool.plan.pages));
        VtStats {
            cache,
            budget: plan.budget,
            gpu_bytes: plan.fixed_bytes + pool_bytes,
            page_bytes: plan.page_bytes,
            resident_bytes: u64::from(cache.resident) * plan.page_bytes,
            base_tiles: self.baked_count,
            base_total: self.baked.len() as u32,
            base_lost: cache.lost_coarse,
            base_builds: self.base_builds,
        }
    }

    pub fn pool_current(&self) -> bool {
        self.pool
            .as_ref()
            .is_some_and(|pool| pool.plan == self.plan)
    }

    pub fn set_debug(&mut self, debug: bool) {
        self.set_flag(FLAG_DEBUG, debug);
    }

    pub fn set_blend(&mut self, blend: bool) {
        self.set_flag(FLAG_BLEND, blend);
    }

    fn set_flag(&mut self, flag: u32, on: bool) {
        let flags = if on {
            self.uniform.flags | flag
        } else {
            self.uniform.flags & !flag
        };
        self.uniform_dirty |= flags != self.uniform.flags;
        self.uniform.flags = flags;
    }

    pub fn set_budget(
        &mut self,
        gpu: &Gpu,
        assets: &mut AssetServer,
        budget: u64,
    ) -> Result<(), StreamError> {
        if budget != self.plan.budget {
            self.plan = budget::plan(
                &self.config.pyramid,
                self.config.geometry,
                self.config.format(),
                budget,
                self.max_layers,
            )?;
            self.config.budget = budget;
        }
        self.provision(gpu, assets);
        Ok(())
    }

    pub fn provision(&mut self, gpu: &Gpu, assets: &mut AssetServer) {
        if self.pool_current() {
            return;
        }
        self.cache
            .reset_pages(self.plan.pages, |handle| assets.release_layer(handle));
        self.pool = None;
        self.pool = Some(self.make_pool(gpu));
    }

    pub fn begin_frame(&mut self) {
        self.cache.begin_frame();
        if self.baked_count + self.unbuilt < self.baked.len() as u32 {
            let range = self.config.pyramid.level_range(0);
            for index in range {
                if !self.baked[index as usize] {
                    let tile = self.config.pyramid.tile(index);
                    self.cache.want_background(tile);
                }
            }
        }
    }

    pub fn request(&mut self, tile: TileId, priority: f32) {
        if self.config.pyramid.contains(tile) {
            self.cache.want(tile, priority);
        }
    }

    pub fn request_region(&mut self, level: u32, min: Vec2, max: Vec2, focus: Vec2) {
        let pyramid = &self.config.pyramid;
        let level = level.min(pyramid.finest());
        let cols = pyramid.cols(level);
        let rows = pyramid.rows(level);
        let scale = Vec2::new(cols as f32, rows as f32);
        let low = (min * scale).floor();
        let high = (max * scale).ceil();
        let y0 = low.y.max(0.0) as u32;
        let y1 = (high.y.min(rows as f32) as u32).max(y0);
        let (x0, x1) = if pyramid.wraps_x() {
            let x0 = low.x as i64;
            (x0, (high.x as i64).max(x0).min(x0 + i64::from(cols)))
        } else {
            (
                i64::from(low.x.max(0.0) as u32),
                i64::from((high.x.min(cols as f32) as u32).max(low.x.max(0.0) as u32)),
            )
        };
        let reach = (high - low).length().max(1.0);
        for y in y0..y1 {
            for x in x0..x1 {
                let center = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let distance = (center - focus * scale).length() / reach;
                let column = x.rem_euclid(i64::from(cols)) as u32;
                self.cache
                    .want(TileId::new(level, column, y), 1.0 - distance.min(1.0));
            }
        }
    }

    pub fn update(&mut self, gpu: &Gpu, assets: &mut AssetServer) -> Result<(), StreamError> {
        self.provision(gpu, assets);
        let Some(pool) = &self.pool else {
            return Ok(());
        };
        let pyramid = &self.config.pyramid;
        let mut loader = AssetLoader {
            assets,
            pool: &pool.texture,
            pyramid,
            border: self.config.geometry.border,
        };
        if let Err((tile, handle)) = self.cache.update(&mut loader) {
            let path = pyramid.path(tile);
            let error = loader.assets.layer_error(handle).cloned();
            loader.assets.release_layer(handle);
            return Err(StreamError::Load { path, error });
        }
        self.since_build = self.since_build.saturating_add(1);
        let build = self.unbuilt > 0
            && (self.cache.stats().loading == 0 || self.since_build >= BASE_BUILD_FRAMES);
        if !self.cache.arrived().is_empty() || build {
            self.finalize(gpu)?;
        }
        self.upload_table(gpu);
        if self.uniform_dirty {
            gpu.queue
                .write_buffer(&self.fixed.uniform, 0, bytemuck::bytes_of(&self.uniform));
            self.uniform_dirty = false;
        }
        Ok(())
    }

    fn finalize(&mut self, gpu: &Gpu) -> Result<(), StreamError> {
        let Some(pool) = &self.pool else {
            return Ok(());
        };
        let geometry = self.config.geometry;
        let pyramid = &self.config.pyramid;
        let fixed = &self.fixed;
        let pool: &wgpu::Texture = &pool.texture;
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("stream.finalize"),
            });
        for arrival in self.cache.arrived() {
            let page = arrival.page;
            self.finisher.fill(
                &mut encoder,
                geometry,
                pool,
                (&fixed.scratch, &fixed.scratch_group),
                page,
            )?;
            let table = self.cache.table();
            let neighbor_page = |dx, dy| {
                pyramid
                    .neighbor(arrival.tile, dx, dy)
                    .and_then(|tile| table.page(tile))
                    .filter(|other| *other != page)
            };
            for (dx, dy) in NEIGHBORS {
                if let Some(other) = neighbor_page(dx, dy) {
                    let strip = finalize::strip(geometry, 0, dx, dy);
                    finalize::copy_region(
                        &mut encoder,
                        (pool, other, 0, strip.source),
                        (pool, page, 0, strip.dest),
                        strip.size,
                    );
                }
            }
            self.finisher.mips(gpu, &mut encoder, pool, page)?;
            for (dx, dy) in NEIGHBORS {
                if let Some(other) = neighbor_page(dx, dy) {
                    for mip in 0..geometry.mips {
                        let strip = finalize::strip(geometry, mip, -dx, -dy);
                        finalize::copy_region(
                            &mut encoder,
                            (pool, page, mip, strip.source),
                            (pool, other, mip, strip.dest),
                            strip.size,
                        );
                    }
                }
            }
            let index = pyramid.index(arrival.tile) as usize;
            if arrival.tile.level == 0 && !self.baked[index] {
                let last = geometry.mips - 1;
                let tile = geometry.tile_at(last);
                finalize::copy_region(
                    &mut encoder,
                    (pool, page, last, [geometry.border_at(last); 2]),
                    (
                        &fixed.base,
                        0,
                        0,
                        [arrival.tile.x * tile, arrival.tile.y * tile],
                    ),
                    [tile; 2],
                );
                self.baked[index] = true;
                self.unbuilt += 1;
            }
        }
        let build = self.unbuilt > 0
            && (self.cache.stats().loading == 0 || self.since_build >= BASE_BUILD_FRAMES);
        if build {
            self.base_mips.encode(&mut encoder)?;
            self.baked_count += self.unbuilt;
            self.unbuilt = 0;
            self.since_build = 0;
            self.base_builds += 1;
        }
        gpu.queue.submit(std::iter::once(encoder.finish()));
        Ok(())
    }

    fn upload_table(&mut self, gpu: &Gpu) {
        let dirty = self.cache.table_mut().take_dirty();
        if dirty == 0 {
            return;
        }
        let pyramid = &self.config.pyramid;
        for level in 0..pyramid.levels() {
            if dirty & (1 << level) == 0 {
                continue;
            }
            let entries = self.cache.table().level_entries(level);
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.fixed.table,
                    mip_level: pyramid.finest() - level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(entries),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pyramid.cols(level) * 4),
                    rows_per_image: Some(pyramid.rows(level)),
                },
                wgpu::Extent3d {
                    width: pyramid.cols(level),
                    height: pyramid.rows(level),
                    depth_or_array_layers: 1,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_core::shader;

    #[test]
    fn sampling_chunk_is_valid_wgsl() {
        let chunk = VirtualTexture::wgsl(2);
        let user = "@fragment fn fs(@location(0) uv: vec2f) -> @location(0) vec4f { return vt_sample(uv, dpdx(uv), dpdy(uv)); }";
        shader::check_wgsl("stream.vt", &[&chunk, user]).unwrap();
    }
}
