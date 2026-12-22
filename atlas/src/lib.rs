mod bench;
mod camera;
mod pass;
mod probe;

pub use bench::{BenchRequest, PAGE_ROOT, PageBench};
pub use camera::{MapCamera, lon_lat_from_uv, uv_from_lon_lat};
pub use pass::MapUniform;

use glam::{DVec2, Vec2};
use zenith_core::graph::Graph;
use zenith_core::scene::{RenderCx, Scene, SceneInit, UpdateCx};
use zenith_core::{ZenithError, wgpu};
use zenith_stream::{Pyramid, VirtualTexture, VtConfig, VtStats};

use pass::{AtlasPass, BACKGROUND};
use probe::Probe;

pub const TILE_ROOT: &str = "cache/earth-tiles";

pub const DEFAULT_BUDGET: u64 = 256 << 20;
const PROBE_SCALE: f32 = 8.0;
const REQUEST_MARGIN: f64 = 0.1;
const MEGABYTE: f64 = 1_048_576.0;

#[derive(Debug)]
pub struct AtlasWorld {
    pub vt: VirtualTexture,
    pub map: MapUniform,
    probe: Option<wgpu::BindGroup>,
}

#[derive(Debug)]
pub struct AtlasScene {
    graph: Graph<AtlasWorld>,
    world: AtlasWorld,
    camera: MapCamera,
    extent: Vec2,
    probe: Probe,
    probe_wanted: bool,
    budget: Option<u64>,
    zoom_before: f64,
    bench: PageBench,
}

fn expect(command: &str, expected: &'static str) -> ZenithError {
    ZenithError::BadCommand {
        command: command.to_owned(),
        expected,
    }
}

impl AtlasScene {
    pub const NAME: &'static str = "atlas";

    pub fn new(init: &mut SceneInit<'_>) -> Result<Self, ZenithError> {
        Self::with_budget(init, DEFAULT_BUDGET)
    }

    pub fn with_budget(init: &mut SceneInit<'_>, budget: u64) -> Result<Self, ZenithError> {
        let gpu = init.gpu;
        let pyramid = Pyramid::earth(TILE_ROOT)?;
        let finest = f64::from(pyramid.level_width(pyramid.finest()));
        let vt = VirtualTexture::new(gpu, VtConfig::new(pyramid, budget)?)?;
        let probe_layout = pass::probe_layout(gpu);
        let mut graph = Graph::new(gpu, init.output_format);
        graph.add_pass(AtlasPass::new(
            gpu,
            graph.output_format(),
            &vt,
            &probe_layout,
        ));
        Ok(Self {
            graph,
            world: AtlasWorld {
                vt,
                map: MapUniform::default(),
                probe: None,
            },
            camera: MapCamera::new(finest),
            extent: Vec2::ONE,
            probe: Probe::new(probe_layout),
            probe_wanted: false,
            budget: None,
            zoom_before: 0.0,
            bench: PageBench::default(),
        })
    }

    pub fn camera(&self) -> &MapCamera {
        &self.camera
    }

    pub fn vt(&self) -> &VirtualTexture {
        &self.world.vt
    }

    pub fn stats(&self) -> VtStats {
        self.world.vt.stats()
    }

    pub fn uv_at(&self, pixel: Vec2) -> DVec2 {
        let width = f64::from(self.extent.x);
        let offset = (pixel.as_dvec2() + DVec2::splat(0.5)) - (self.extent * 0.5).as_dvec2();
        self.camera.center() + offset * self.camera.pixel_uv(width)
    }

    pub fn finest_texels_per_pixel(&self) -> f64 {
        let pyramid = self.world.vt.pyramid();
        f64::from(pyramid.level_width(pyramid.finest()))
            / self.camera.world_pixels(f64::from(self.extent.x))
    }

    fn request_visible(&mut self) {
        let width = f64::from(self.extent.x);
        let pixel = self.camera.pixel_uv(width);
        let half = (self.extent * 0.5).as_dvec2() * pixel * (1.0 + REQUEST_MARGIN);
        let center = self.camera.center();
        let density = self.finest_texels_per_pixel();
        let pyramid = self.world.vt.pyramid();
        let level = pyramid.level_for_density(density as f32);
        let base_only = density
            >= f64::from(pyramid.finest() + self.world.vt.config().geometry.mips - 1).exp2();
        let vt = &mut self.world.vt;
        vt.begin_frame();
        if base_only {
            return;
        }
        let (min, max) = ((center - half).as_vec2(), (center + half).as_vec2());
        let focus = center.as_vec2();
        vt.request_region(level, min, max, focus);
        let zooming_in = self.camera.zoom() > self.zoom_before + 1e-4;
        if zooming_in && level < vt.pyramid().finest() {
            vt.request_region(level + 1, min, max, focus);
        }
    }

    fn write_uniform(&mut self) {
        let width = f64::from(self.extent.x);
        let pixel = self.camera.pixel_uv(width);
        self.world.map = MapUniform {
            center: self.camera.center().as_vec2().to_array(),
            pixel_uv: pixel.as_vec2().to_array(),
            half_screen: (self.extent * 0.5).to_array(),
            probe_scale: PROBE_SCALE,
            probe_shown: f32::from(u8::from(self.world.probe.is_some())),
            background: BACKGROUND,
        };
    }
}

impl Scene for AtlasScene {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
        let value = |index: usize| arguments.get(index).copied().map(f64::from);
        match command {
            "view" => {
                let (Some(lon), Some(lat), Some(zoom)) = (value(0), value(1), value(2)) else {
                    return Err(expect(command, "lon,lat,zoom"));
                };
                self.camera.set_view(uv_from_lon_lat(lon, lat), zoom);
            }
            "fly" => {
                let (Some(lon), Some(lat), Some(zoom), Some(seconds)) =
                    (value(0), value(1), value(2), value(3))
                else {
                    return Err(expect(command, "lon,lat,zoom,seconds"));
                };
                self.camera.fly_to(uv_from_lon_lat(lon, lat), zoom, seconds);
            }
            "budget" => {
                let Some(megabytes) = value(0).filter(|megabytes| *megabytes > 0.0) else {
                    return Err(expect(command, "a budget in megabytes"));
                };
                self.budget = Some((megabytes * MEGABYTE) as u64);
            }
            "ktx2" => {
                let whole: Vec<u32> = arguments
                    .iter()
                    .filter(|value| value.is_finite() && **value >= 0.0)
                    .map(|value| *value as u32)
                    .collect();
                let [level_width, row, col, rows, cols, rounds] = whole[..] else {
                    return Err(expect(command, "level-width,row,col,rows,cols,rounds"));
                };
                self.bench.request(BenchRequest {
                    level_width,
                    row,
                    col,
                    rows,
                    cols,
                    rounds,
                });
            }
            "debug" | "blend" | "probe" => {
                let Some(on) = value(0) else {
                    return Err(expect(command, "0 or 1"));
                };
                let on = on != 0.0;
                match command {
                    "debug" => self.world.vt.set_debug(on),
                    "blend" => self.world.vt.set_blend(on),
                    _ => self.probe_wanted = on,
                }
            }
            _ => {
                return Err(ZenithError::UnknownCommand {
                    scene: Self::NAME,
                    command: command.to_owned(),
                });
            }
        }
        Ok(())
    }

    fn query(&self, query: &str, values: &mut [f32]) -> Result<usize, ZenithError> {
        let stats = self.world.vt.stats();
        let lon_lat = lon_lat_from_uv(self.camera.center());
        let bench = self.bench.report();
        let answer: &[f64] = match query {
            "view" => &[lon_lat.x, lon_lat.y, self.camera.zoom()],
            "stats" => &[
                f64::from(stats.cache.resident),
                f64::from(stats.cache.pages),
                f64::from(stats.cache.loading),
                stats.cache.loaded as f64,
                stats.cache.evicted as f64,
                stats.cache.cancelled as f64,
                stats.resident_bytes as f64 / MEGABYTE,
                stats.gpu_bytes as f64 / MEGABYTE,
                stats.budget as f64 / MEGABYTE,
                f64::from(stats.base_tiles),
                f64::from(stats.base_total),
                self.finest_texels_per_pixel(),
                f64::from(stats.cache.wanted),
                stats.cache.started as f64,
            ],
            "probe" => &[f64::from(self.probe.ready_count())],
            "ktx2" => &bench,
            _ => {
                return Err(ZenithError::UnknownQuery {
                    scene: Self::NAME,
                    query: query.to_owned(),
                });
            }
        };
        let written = answer.len().min(values.len());
        for (slot, value) in values.iter_mut().zip(answer) {
            *slot = *value as f32;
        }
        Ok(written)
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        self.extent = cx.output_extent.as_vec2().max(Vec2::ONE);
        if let Some(budget) = self.budget.take() {
            self.world.vt.set_budget(cx.gpu, cx.assets, budget)?;
        }
        self.zoom_before = self.camera.zoom();
        self.camera
            .update(cx.input, f64::from(cx.time.dt), self.extent);
        self.request_visible();
        self.world.vt.update(cx.gpu, cx.assets)?;
        self.probe
            .update(cx.gpu, cx.assets, self.probe_wanted, &mut self.world.probe)?;
        self.bench
            .update(cx.gpu, cx.assets, self.world.vt.config().geometry)?;
        self.write_uniform();
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        let camera: zenith_core::camera::CameraUniform = bytemuck::Zeroable::zeroed();
        self.graph.render(cx, &self.world, |_| camera)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_core::shader;

    #[test]
    fn atlas_shader_is_valid_wgsl() {
        let chunk = VirtualTexture::wgsl(pass::VT_GROUP);
        shader::check_wgsl("atlas", &pass::sources(&chunk)).unwrap();
    }
}
