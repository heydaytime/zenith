use wasm_bindgen::prelude::wasm_bindgen;
use zenith_core::frame::Percentiles;
use zenith_core::quality::QualityMode;
use zenith_core::scene::Scene;
use zenith_core::texture::memory::MemoryCategory;

use crate::runtime::Runtime;

#[wasm_bindgen]
#[derive(Debug)]
pub struct Stats {
    interval: Percentiles,
    interval_mean: f32,
    fps: f32,
    cpu_ms: f32,
    cpu: Percentiles,
    gpu_ms: f32,
    gpu: Percentiles,
    gpu_samples: u32,
    gpu_timing: bool,
    pass_names: Vec<String>,
    pass_ms: Vec<f32>,
    pass_p50: Vec<f32>,
    pass_p95: Vec<f32>,
    draw_calls: u32,
    triangles: u32,
    memory_bytes: f64,
    memory_names: Vec<String>,
    memory_category_bytes: Vec<f64>,
    render_scale: f32,
    quality: String,
    quality_mode: String,
    refresh_hz: f32,
    budget_ms: f32,
    load: u32,
    width: u32,
    height: u32,
    frames: f64,
    scene: String,
    adapter: String,
    features: Vec<String>,
}

impl Stats {
    pub(crate) fn capture(runtime: &Runtime) -> Self {
        let stats = &runtime.stats;
        let mean_interval = stats.interval_ms.mean();
        let size = runtime.surface.size();
        let memory = runtime.gpu.memory().report();
        let governor = runtime.governor.state();
        Self {
            interval: stats.interval_ms.percentiles(),
            interval_mean: mean_interval,
            fps: if mean_interval > 0.0 {
                1000.0 / mean_interval
            } else {
                0.0
            },
            cpu_ms: stats.cpu_ms.mean(),
            cpu: stats.cpu_ms.percentiles(),
            gpu_ms: stats.gpu_ms.mean(),
            gpu: stats.gpu_ms.percentiles(),
            gpu_samples: stats.gpu_ms.len() as u32,
            gpu_timing: stats.has_gpu_timing(),
            pass_names: stats
                .passes()
                .iter()
                .map(|pass| pass.name.to_owned())
                .collect(),
            pass_ms: stats.passes().iter().map(|pass| pass.ms.mean()).collect(),
            pass_p50: stats
                .passes()
                .iter()
                .map(|pass| pass.ms.percentiles().p50)
                .collect(),
            pass_p95: stats
                .passes()
                .iter()
                .map(|pass| pass.ms.percentiles().p95)
                .collect(),
            draw_calls: stats.draws.latest().unwrap_or_default() as u32,
            triangles: stats.triangles.latest().unwrap_or_default() as u32,
            memory_bytes: memory.total() as f64,
            memory_names: MemoryCategory::ALL
                .iter()
                .map(|category| category.name().to_owned())
                .collect(),
            memory_category_bytes: MemoryCategory::ALL
                .iter()
                .map(|category| memory.bytes(*category) as f64)
                .collect(),
            render_scale: runtime.render_scale(),
            quality: governor.level.name().to_owned(),
            quality_mode: match governor.mode {
                QualityMode::Auto => "auto".to_owned(),
                QualityMode::Pinned(level) => level.name().to_owned(),
            },
            refresh_hz: governor.refresh_hz,
            budget_ms: governor.budget_ms,
            load: runtime.load,
            width: size.x,
            height: size.y,
            frames: runtime.frames as f64,
            scene: runtime.scene.name().to_owned(),
            adapter: runtime.gpu.description(),
            features: runtime
                .gpu
                .granted()
                .map(|feature| feature.name().to_owned())
                .collect(),
        }
    }
}

#[wasm_bindgen]
impl Stats {
    #[wasm_bindgen(getter)]
    pub fn interval_p50(&self) -> f32 {
        self.interval.p50
    }

    #[wasm_bindgen(getter)]
    pub fn interval_p95(&self) -> f32 {
        self.interval.p95
    }

    #[wasm_bindgen(getter)]
    pub fn interval_p99(&self) -> f32 {
        self.interval.p99
    }

    #[wasm_bindgen(getter)]
    pub fn interval_mean(&self) -> f32 {
        self.interval_mean
    }

    #[wasm_bindgen(getter)]
    pub fn fps(&self) -> f32 {
        self.fps
    }

    #[wasm_bindgen(getter)]
    pub fn cpu_ms(&self) -> f32 {
        self.cpu_ms
    }

    #[wasm_bindgen(getter)]
    pub fn cpu_p50(&self) -> f32 {
        self.cpu.p50
    }

    #[wasm_bindgen(getter)]
    pub fn cpu_p95(&self) -> f32 {
        self.cpu.p95
    }

    #[wasm_bindgen(getter)]
    pub fn gpu_ms(&self) -> f32 {
        self.gpu_ms
    }

    #[wasm_bindgen(getter)]
    pub fn gpu_p50(&self) -> f32 {
        self.gpu.p50
    }

    #[wasm_bindgen(getter)]
    pub fn gpu_p95(&self) -> f32 {
        self.gpu.p95
    }

    #[wasm_bindgen(getter)]
    pub fn gpu_samples(&self) -> u32 {
        self.gpu_samples
    }

    #[wasm_bindgen(getter)]
    pub fn gpu_timing(&self) -> bool {
        self.gpu_timing
    }

    #[wasm_bindgen(getter)]
    pub fn pass_names(&self) -> Vec<String> {
        self.pass_names.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn pass_ms(&self) -> Vec<f32> {
        self.pass_ms.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn pass_p50(&self) -> Vec<f32> {
        self.pass_p50.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn pass_p95(&self) -> Vec<f32> {
        self.pass_p95.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn draw_calls(&self) -> u32 {
        self.draw_calls
    }

    #[wasm_bindgen(getter)]
    pub fn triangles(&self) -> u32 {
        self.triangles
    }

    #[wasm_bindgen(getter)]
    pub fn memory_bytes(&self) -> f64 {
        self.memory_bytes
    }

    #[wasm_bindgen(getter)]
    pub fn memory_names(&self) -> Vec<String> {
        self.memory_names.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn memory_category_bytes(&self) -> Vec<f64> {
        self.memory_category_bytes.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn render_scale(&self) -> f32 {
        self.render_scale
    }

    #[wasm_bindgen(getter)]
    pub fn quality(&self) -> String {
        self.quality.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn quality_mode(&self) -> String {
        self.quality_mode.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn refresh_hz(&self) -> f32 {
        self.refresh_hz
    }

    #[wasm_bindgen(getter)]
    pub fn budget_ms(&self) -> f32 {
        self.budget_ms
    }

    #[wasm_bindgen(getter)]
    pub fn load(&self) -> u32 {
        self.load
    }

    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.height
    }

    #[wasm_bindgen(getter)]
    pub fn frames(&self) -> f64 {
        self.frames
    }

    #[wasm_bindgen(getter)]
    pub fn scene(&self) -> String {
        self.scene.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn adapter(&self) -> String {
        self.adapter.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn features(&self) -> Vec<String> {
        self.features.clone()
    }
}
