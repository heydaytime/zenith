use web_sys::{HtmlCanvasElement, Performance, Window};
use zenith_core::assets::AssetServer;
use zenith_core::frame::{FrameClock, FrameStats, FrameTime};
use zenith_core::glam::UVec2;
use zenith_core::input::InputState;
use zenith_core::quality::{FrameSample, Governor, QualityMode, Recipe};
use zenith_core::scene::{RenderCx, RenderTarget, Scene, SceneInit, UpdateCx};
use zenith_core::surface::RenderSurface;
use zenith_core::{Gpu, ZenithError};
use zenith_scenes::AnyScene;

use crate::sizing::fit;

pub(crate) const DEFAULT_MAX_PIXELS: u32 = 6016 * 3384;
pub(crate) const MAX_LOAD: u32 = 256;

#[derive(Debug)]
pub(crate) struct Sizing {
    pub(crate) fixed: Option<UVec2>,
    pub(crate) observed: Option<UVec2>,
    pub(crate) max_pixels: u32,
}

impl Sizing {
    pub(crate) fn pixel_ratio(&self, window: &Window, size: UVec2) -> f32 {
        let ratio = window.device_pixel_ratio();
        match self.observed {
            Some(observed) if observed.x > 0 => {
                (f64::from(size.x) * ratio / f64::from(observed.x)) as f32
            }
            _ => ratio as f32,
        }
    }

    pub(crate) fn pixel_size(
        &self,
        window: &Window,
        canvas: &HtmlCanvasElement,
        max_side: u32,
    ) -> UVec2 {
        let (width, height) = match (self.fixed, self.observed) {
            (Some(size), _) | (None, Some(size)) => (f64::from(size.x), f64::from(size.y)),
            (None, None) => {
                let ratio = window.device_pixel_ratio();
                (
                    f64::from(canvas.client_width()) * ratio,
                    f64::from(canvas.client_height()) * ratio,
                )
            }
        };
        UVec2::from(fit(width, height, self.max_pixels, max_side))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct InputLog {
    pub(crate) pointer_downs: u32,
    pub(crate) pointer_moves: u32,
    pub(crate) pointer_ups: u32,
    pub(crate) wheel_pixels: f32,
    pub(crate) pinch_log: f32,
    pub(crate) keys_pressed: u32,
    pub(crate) touch_pointers: u32,
}

impl InputLog {
    pub(crate) fn write(&self, values: &mut [f32]) -> usize {
        let all = [
            self.pointer_downs as f32,
            self.pointer_moves as f32,
            self.pointer_ups as f32,
            self.wheel_pixels,
            self.pinch_log,
            self.keys_pressed as f32,
            self.touch_pointers as f32,
        ];
        let count = all.len().min(values.len());
        values[..count].copy_from_slice(&all[..count]);
        count
    }
}

#[derive(Debug)]
pub(crate) struct Runtime {
    pub(crate) gpu: Gpu,
    pub(crate) surface: RenderSurface,
    pub(crate) canvas: HtmlCanvasElement,
    pub(crate) window: Window,
    pub(crate) performance: Performance,
    pub(crate) assets: AssetServer,
    pub(crate) scene: AnyScene,
    pub(crate) compiled: bool,
    pub(crate) pipelines: usize,
    pub(crate) input: InputState,
    pub(crate) input_log: InputLog,
    pub(crate) clock: FrameClock,
    pub(crate) stats: FrameStats,
    pub(crate) governor: Governor,
    pub(crate) recipe: Recipe,
    pub(crate) sizing: Sizing,
    pub(crate) frames: u64,
    pub(crate) load: u32,
    pub(crate) paused_ms: f64,
    pub(crate) last_now_ms: Option<f64>,
    pub(crate) resuming: bool,
}

impl Runtime {
    pub(crate) fn set_scene(&mut self, name: &str) -> Result<(), ZenithError> {
        let scope = self.assets.begin_scope();
        let scene = AnyScene::create(
            name,
            &mut SceneInit {
                gpu: &self.gpu,
                output_format: self.surface.format(),
                assets: &mut self.assets,
            },
        )?;
        self.scene = scene;
        self.compiled = false;
        self.pipelines = self.gpu.compiling();
        self.assets.release_before(scope);
        self.stats = FrameStats::default();
        self.recipe = self.scene.set_quality(self.governor.level());
        self.governor.restart();
        Ok(())
    }

    pub(crate) fn set_quality(&mut self, mode: QualityMode) {
        let level = self.governor.set_mode(mode);
        self.recipe = self.scene.set_quality(level);
    }

    pub(crate) fn compiled_share(&self) -> f32 {
        let left = self.gpu.compiling();
        if self.compiled || left == 0 {
            return 1.0;
        }
        1.0 - left as f32 / self.pipelines.max(left) as f32
    }

    pub(crate) fn pixel_ratio(&self) -> f32 {
        self.sizing.pixel_ratio(&self.window, self.surface.size())
    }

    pub(crate) fn reset_stats(&mut self) {
        self.stats.clear_samples();
    }

    pub(crate) fn pause(&mut self) {
        self.resuming = true;
    }

    pub(crate) fn frame(&mut self, now_ms: f64) -> Result<(), ZenithError> {
        let started = self.performance.now();
        self.gpu.check()?;
        let resumed = std::mem::take(&mut self.resuming);
        if resumed && let Some(last) = self.last_now_ms {
            self.paused_ms += (now_ms - last).max(0.0);
        }
        self.last_now_ms = Some(now_ms);
        let time = self
            .clock
            .tick_paced(now_ms - self.paused_ms, self.governor.pace_ms());
        self.draw(time)?;
        for _ in 1..self.load {
            self.draw(FrameTime { dt: 0.0, ..time })?;
        }
        if !self.compiled {
            return Ok(());
        }
        let cpu_ms = (self.performance.now() - started) as f32;
        if resumed {
            self.stats.cpu_ms.push(cpu_ms);
        } else {
            self.stats.record_frame(self.clock.interval_ms(), cpu_ms);
        }
        let sample = FrameSample {
            now_ms,
            gpu_ms: self
                .stats
                .take_gpu_mean()
                .map(|mean| mean * self.load as f32),
        };
        if self.scene.at_rest() {
            self.governor.rest();
        } else if let Some(level) = self.governor.observe(sample) {
            self.recipe = self.scene.set_quality(level);
        }
        Ok(())
    }

    pub(crate) fn render_scale(&self) -> f32 {
        self.recipe
            .render_scale(self.pixel_ratio(), self.scene.at_rest())
    }

    pub(crate) fn redraw(&mut self) -> Result<(), ZenithError> {
        self.gpu.check()?;
        let time = FrameTime {
            dt: 0.0,
            ..self.clock.time()
        };
        self.draw(time)
    }

    fn draw(&mut self, time: FrameTime) -> Result<(), ZenithError> {
        let max_side = self.gpu.limits().max_texture_dimension_2d;
        let size = self.sizing.pixel_size(&self.window, &self.canvas, max_side);
        if size != self.surface.size() {
            self.canvas.set_width(size.x);
            self.canvas.set_height(size.y);
            self.surface.resize(&self.gpu, size);
        }
        self.compiled = self.compiled || self.gpu.compiling() == 0;
        if self.compiled {
            self.assets.poll(&self.gpu)?;
        }
        self.scene.update(&mut UpdateCx {
            gpu: &self.gpu,
            time,
            input: &self.input,
            assets: &mut self.assets,
            output_extent: size,
        })?;
        self.input.end_frame();
        if !self.compiled {
            return Ok(());
        }
        let Some(frame) = self.surface.acquire(&self.gpu)? else {
            return Ok(());
        };
        self.scene.render(&mut RenderCx {
            gpu: &self.gpu,
            time,
            output: RenderTarget {
                view: &frame.view,
                format: self.surface.format(),
                extent: size,
            },
            render_scale: self.render_scale(),
            assets: &self.assets,
            stats: &mut self.stats,
        })?;
        frame.present(&self.gpu);
        self.frames += 1;
        Ok(())
    }
}
