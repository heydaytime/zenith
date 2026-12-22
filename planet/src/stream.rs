use std::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3, UVec2};
use zenith_core::assets::AssetServer;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, ZenithError, wgpu};
use zenith_stream::{Pyramid, TileId, VirtualTexture, VtConfig, VtStats};

use crate::camera::{CameraFrame, GROUND_RADIUS_KM};
use crate::geo::{east, north, sphere_entry};

pub const TILE_ROOT: &str = "cache/earth-tiles";
pub const DEFAULT_BUDGET: u64 = 256 << 20;
pub const ANISOTROPY: f64 = 4.0;
pub const FADE_SECONDS: f32 = 0.45;
const GRID: UVec2 = UVec2::new(32, 18);
const MAX_GRADIENT: f64 = 0.5;
const FACING_LIMIT: f64 = -0.02;
const NEVER: f32 = -1.0e6;
const HEADROOM_PAGES: u32 = 2;
const MAX_BIAS: u32 = 4;
const MAX_TILES_PER_CELL: i64 = 16;
const PREFETCH_FROM: f64 = 0.45;
const PREFETCH_PRIORITY: f64 = 0.45;
const MEGABYTE: f64 = 1_048_576.0;
const MAX_PAGES: u32 = 1 << 16;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sample {
    uv: DVec2,
    reach: DVec2,
    lod: f64,
    hit: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Region {
    low: DVec2,
    high: DVec2,
    lod: f64,
}

#[derive(Debug)]
pub struct EarthStream {
    vt: VirtualTexture,
    arrivals: TrackedBuffer,
    never: Vec<f32>,
    samples: Vec<Sample>,
    requested: Vec<TileId>,
    marked: Vec<bool>,
    footprint: u32,
    pending_budget: Option<u64>,
    clock: f32,
    landed: f32,
    bias: u32,
    missing: u32,
    enabled: bool,
}

pub fn equirect_uv(normal: DVec3) -> DVec2 {
    let longitude = normal.x.atan2(normal.z);
    let latitude = normal.y.clamp(-1.0, 1.0).asin();
    DVec2::new(longitude / TAU + 0.5, 0.5 - latitude / PI)
}

fn equirect_gradient(normal: DVec3, offset: DVec3) -> DVec2 {
    let cos_latitude = DVec2::new(normal.x, normal.z).length().max(1e-4);
    let du = offset.dot(east(normal)) / (TAU * GROUND_RADIUS_KM * cos_latitude);
    let dv = -offset.dot(north(normal)) / (PI * GROUND_RADIUS_KM);
    DVec2::new(du, dv).clamp(DVec2::splat(-MAX_GRADIENT), DVec2::splat(MAX_GRADIENT))
}

pub fn texel_lod(finest: DVec2, gx: DVec2, gy: DVec2) -> f64 {
    let x = (gx * finest).length_squared();
    let y = (gy * finest).length_squared();
    let (major, minor) = (x.max(y), x.min(y));
    0.5 * (major / (ANISOTROPY * ANISOTROPY))
        .max(minor)
        .max(1e-20)
        .log2()
}

fn sample_at(frame: &CameraFrame, size: DVec2, pixel: DVec2, finest: DVec2) -> Sample {
    let right = frame.scaled_right();
    let up = frame.scaled_up();
    let ndc = DVec2::new(pixel.x / size.x * 2.0 - 1.0, 1.0 - pixel.y / size.y * 2.0);
    let raw = frame.through(ndc);
    let scale = raw.length();
    let direction = raw / scale;
    let Some(distance) = sphere_entry(frame.eye, direction, GROUND_RADIUS_KM) else {
        return Sample::default();
    };
    let normal = (frame.eye + direction * distance).normalize();
    let facing = direction.dot(normal).min(FACING_LIMIT);
    let footprint = |step: DVec3| {
        let ray = (step - direction * direction.dot(step)) / scale;
        equirect_gradient(
            normal,
            (ray - direction * (ray.dot(normal) / facing)) * distance,
        )
    };
    let gx = footprint(right * (2.0 / size.x));
    let gy = footprint(-up * (2.0 / size.y));
    Sample {
        uv: equirect_uv(normal),
        reach: gx.abs() + gy.abs(),
        lod: texel_lod(finest, gx, gy),
        hit: true,
    }
}

fn unwrap_u(u: f64, reference: f64) -> f64 {
    u - (u - reference).round()
}

fn pole_pixel(frame: &CameraFrame, size: DVec2, pole: DVec3) -> Option<DVec2> {
    let point = pole * GROUND_RADIUS_KM;
    let toward = point - frame.eye;
    if toward.dot(pole) >= 0.0 {
        return None;
    }
    let ndc = frame.project(toward.normalize())?;
    ((-1.0..=1.0).contains(&ndc.x) && (-1.0..=1.0).contains(&ndc.y)).then(|| {
        DVec2::new(
            f64::midpoint(ndc.x, 1.0) * size.x,
            (1.0 - ndc.y) * 0.5 * size.y,
        )
    })
}

impl EarthStream {
    pub fn new(gpu: &Gpu, budget: u64) -> Result<Self, ZenithError> {
        let pyramid = Pyramid::earth(TILE_ROOT)?;
        let vt = VirtualTexture::new(gpu, VtConfig::new(pyramid, budget)?)?;
        let capacity = gpu.limits().max_texture_array_layers.clamp(1, MAX_PAGES) as usize;
        let never = vec![NEVER; capacity];
        let arrivals = gpu.buffer_init(
            "planet.arrivals",
            bytemuck::cast_slice(&never),
            wgpu::BufferUsages::STORAGE,
            MemoryCategory::Buffers,
        );
        let tiles = vt.pyramid().tile_count() as usize;
        Ok(Self {
            vt,
            arrivals,
            never,
            samples: vec![Sample::default(); ((GRID.x + 1) * (GRID.y + 1)) as usize],
            requested: Vec::with_capacity(tiles),
            marked: vec![false; tiles],
            footprint: 0,
            pending_budget: None,
            clock: 0.0,
            landed: NEVER,
            bias: 0,
            missing: 0,
            enabled: true,
        })
    }

    pub fn vt(&self) -> &VirtualTexture {
        &self.vt
    }

    pub fn arrivals(&self) -> &TrackedBuffer {
        &self.arrivals
    }

    pub fn clock(&self) -> f32 {
        self.clock
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn set_budget(&mut self, bytes: u64) {
        self.pending_budget = Some(bytes);
    }

    pub fn stats(&self) -> VtStats {
        self.vt.stats()
    }

    pub fn ready(&self) -> bool {
        if !self.enabled {
            return true;
        }
        let stats = self.vt.stats();
        self.pending_budget.is_none()
            && stats.base_tiles + stats.base_lost == stats.base_total
            && stats.cache.loading == 0
            && self.missing == 0
    }

    pub fn quiet(&self) -> bool {
        if !self.enabled {
            return true;
        }
        let cache = self.vt.stats().cache;
        self.pending_budget.is_none()
            && cache.loading == 0
            && cache.retrying == 0
            && self.missing == 0
            && self.clock - self.landed >= FADE_SECONDS
    }

    pub fn update(
        &mut self,
        gpu: &Gpu,
        assets: &mut AssetServer,
        dt: f32,
        view: &CameraFrame,
        extent: UVec2,
        destination: Option<(CameraFrame, f64)>,
    ) -> Result<(), ZenithError> {
        if let Some(budget) = self.pending_budget.take()
            && budget != self.vt.stats().budget
        {
            self.vt.set_budget(gpu, assets, budget)?;
            gpu.queue
                .write_buffer(&self.arrivals, 0, bytemuck::cast_slice(&self.never));
        }
        self.vt.provision(gpu, assets);
        self.clock += dt.max(0.0);
        if !self.enabled {
            return Ok(());
        }
        let size = extent.max(UVec2::ONE).as_dvec2();
        let prefetch = destination
            .filter(|(_, progress)| *progress >= PREFETCH_FROM)
            .map(|(frame, _)| frame);
        let pages = self.vt.stats().cache.pages;
        for bias in 0..=MAX_BIAS {
            self.vt.begin_frame();
            self.forget_requests();
            self.bias = bias;
            self.want_view(view, size, 1.0);
            if let Some(frame) = &prefetch {
                self.want_view(frame, size, PREFETCH_PRIORITY);
            }
            if self.footprint + HEADROOM_PAGES <= pages {
                break;
            }
        }
        self.vt.update(gpu, assets)?;
        if !self.vt.arrivals().is_empty() {
            self.landed = self.clock;
        }
        for arrival in self.vt.arrivals() {
            gpu.queue.write_buffer(
                &self.arrivals,
                u64::from(arrival.page) * 4,
                bytemuck::bytes_of(&self.clock),
            );
        }
        let vt = &self.vt;
        self.missing = self
            .requested
            .iter()
            .filter(|tile| {
                !vt.lost(**tile)
                    && vt
                        .resolved(**tile)
                        .is_none_or(|(level, _)| level != tile.level)
            })
            .count() as u32;
        Ok(())
    }

    fn forget_requests(&mut self) {
        let pyramid = self.vt.pyramid();
        for tile in self.requested.drain(..) {
            let mut current = Some(tile);
            while let Some(tile) = current {
                let slot = &mut self.marked[pyramid.index(tile) as usize];
                if !*slot {
                    break;
                }
                *slot = false;
                current = tile.parent();
            }
        }
        self.footprint = 0;
    }

    fn finest(&self) -> DVec2 {
        let pyramid = self.vt.pyramid();
        let finest = pyramid.finest();
        DVec2::new(
            f64::from(pyramid.level_width(finest)),
            f64::from(pyramid.level_height(finest)),
        )
    }

    fn want_view(&mut self, frame: &CameraFrame, size: DVec2, weight: f64) {
        let finest = self.finest();
        let columns = GRID.x + 1;
        for row in 0..=GRID.y {
            for column in 0..=GRID.x {
                let pixel = DVec2::new(
                    f64::from(column) / f64::from(GRID.x),
                    f64::from(row) / f64::from(GRID.y),
                ) * size;
                self.samples[(row * columns + column) as usize] =
                    sample_at(frame, size, pixel, finest);
            }
        }
        let cell = size / GRID.as_dvec2();
        let poles = [DVec3::Y, DVec3::NEG_Y]
            .map(|pole| pole_pixel(frame, size, pole).map(|pixel| (pixel / cell).floor()));
        for row in 0..GRID.y {
            for column in 0..GRID.x {
                let corners = [
                    (column, row),
                    (column + 1, row),
                    (column, row + 1),
                    (column + 1, row + 1),
                ]
                .map(|(x, y)| self.samples[(y * columns + x) as usize]);
                let Some(mut region) = Self::cell_region(&corners) else {
                    continue;
                };
                let here = DVec2::new(f64::from(column), f64::from(row));
                for (pole, north_pole) in poles.iter().zip([true, false]) {
                    if pole.is_some_and(|pole| (pole - here).abs().max_element() <= 1.0) {
                        region.low.x = 0.0;
                        region.high.x = 1.0;
                        if north_pole {
                            region.low.y = 0.0;
                        } else {
                            region.high.y = 1.0;
                        }
                    }
                }
                let center = (here + 0.5) / GRID.as_dvec2() * 2.0 - 1.0;
                let priority = weight * (1.0 - 0.5 * center.length() / 2.0_f64.sqrt());
                self.want_region(region, priority);
            }
        }
    }

    fn cell_region(corners: &[Sample; 4]) -> Option<Region> {
        let reference = corners.iter().find(|sample| sample.hit)?.uv.x;
        let partial = corners.iter().any(|sample| !sample.hit);
        let mut region = Region {
            low: DVec2::splat(f64::INFINITY),
            high: DVec2::splat(f64::NEG_INFINITY),
            lod: f64::INFINITY,
        };
        for sample in corners.iter().filter(|sample| sample.hit) {
            let uv = DVec2::new(unwrap_u(sample.uv.x, reference), sample.uv.y);
            let reach = if partial {
                sample.reach * f64::from(GRID.x.max(GRID.y))
            } else {
                sample.reach * 2.0
            };
            region.low = region.low.min(uv - reach);
            region.high = region.high.max(uv + reach);
            region.lod = region.lod.min(sample.lod);
        }
        Some(region)
    }

    fn want_region(&mut self, region: Region, priority: f64) {
        let pyramid = self.vt.pyramid();
        let finest = pyramid.finest();
        let lod = region.lod + f64::from(self.bias);
        if lod >= f64::from(finest + self.vt.config().geometry.mips - 1) {
            return;
        }
        let step = lod.floor().clamp(0.0, f64::from(finest)) as u32;
        let mut level = finest - step;
        loop {
            let cols = i64::from(pyramid.cols(level));
            let rows = i64::from(pyramid.rows(level));
            let mut x0 = (region.low.x * cols as f64).floor() as i64;
            let mut x1 = (region.high.x * cols as f64).floor() as i64;
            if x1 - x0 + 1 >= cols {
                (x0, x1) = (0, cols - 1);
            }
            let y0 = ((region.low.y * rows as f64).floor() as i64).clamp(0, rows - 1);
            let y1 = ((region.high.y * rows as f64).floor() as i64).clamp(y0, rows - 1);
            if (x1 - x0 + 1) * (y1 - y0 + 1) > MAX_TILES_PER_CELL && level > 0 {
                level -= 1;
                continue;
            }
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let tile = TileId::new(level, x.rem_euclid(cols) as u32, y as u32);
                    self.want(tile, priority as f32);
                }
            }
            return;
        }
    }

    fn want(&mut self, tile: TileId, priority: f32) {
        self.vt.request(tile, priority);
        let pyramid = self.vt.pyramid();
        if self.marked[pyramid.index(tile) as usize] {
            return;
        }
        self.requested.push(tile);
        let mut current = Some(tile);
        while let Some(tile) = current {
            let slot = &mut self.marked[pyramid.index(tile) as usize];
            if *slot {
                break;
            }
            *slot = true;
            self.footprint += 1;
            current = tile.parent();
        }
    }

    pub fn query(&self) -> [f32; 14] {
        let stats = self.vt.stats();
        [
            stats.cache.resident as f32,
            stats.cache.pages as f32,
            stats.cache.loading as f32,
            self.missing as f32,
            (stats.resident_bytes as f64 / MEGABYTE) as f32,
            (stats.gpu_bytes as f64 / MEGABYTE) as f32,
            (stats.budget as f64 / MEGABYTE) as f32,
            stats.base_tiles as f32,
            stats.base_total as f32,
            stats.cache.loaded as f32,
            stats.cache.evicted as f32,
            self.bias as f32,
            stats.cache.failed as f32,
            stats.cache.lost as f32,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{GlobeCamera, GlobePose};

    fn frame(latitude: f64, longitude: f64, altitude: f64, pitch: f64, size: DVec2) -> CameraFrame {
        let pose = GlobePose {
            latitude: latitude.to_radians(),
            longitude: longitude.to_radians(),
            altitude,
            heading: 0.0,
            tilt: 0.0,
            roll: 0.0,
        }
        .with_pitch(pitch.to_radians());
        GlobeCamera::new(pose, 40.0_f64.to_radians()).frame(size.as_uvec2())
    }

    #[test]
    fn a_nadir_view_at_one_to_one_asks_for_the_finest_level() {
        let finest = DVec2::new(86_400.0, 43_200.0);
        let size = DVec2::new(1920.0, 1080.0);
        let low = sample_at(&frame(0.0, 0.0, 600.0, 0.0, size), size, size * 0.5, finest);
        assert!(low.hit);
        assert!(low.lod.abs() < 0.6, "lod {}", low.lod);
        assert!((low.uv - DVec2::splat(0.5)).length() < 1e-6);
        let high = sample_at(
            &frame(0.0, 0.0, 19_200.0, 0.0, size),
            size,
            size * 0.5,
            finest,
        );
        assert!((high.lod - low.lod - 5.0).abs() < 0.1, "lod {}", high.lod);
    }

    #[test]
    fn regions_unwrap_across_the_antimeridian() {
        let mut corners = [Sample {
            uv: DVec2::new(0.999, 0.5),
            reach: DVec2::ZERO,
            lod: 2.0,
            hit: true,
        }; 4];
        corners[1].uv.x = 0.001;
        corners[3].uv.x = 0.002;
        let region = EarthStream::cell_region(&corners).unwrap();
        assert!((region.low.x - 0.999).abs() < 1e-9);
        assert!((region.high.x - 1.002).abs() < 1e-9);
    }

    #[test]
    fn a_visible_pole_projects_inside_the_screen() {
        let size = DVec2::new(1280.0, 720.0);
        let pixel = pole_pixel(&frame(90.0, 0.0, 5000.0, 0.0, size), size, DVec3::Y).unwrap();
        assert!((pixel - size * 0.5).length() < 1e-6);
        assert!(pole_pixel(&frame(90.0, 0.0, 5000.0, 0.0, size), size, DVec3::NEG_Y).is_none());
    }
}
