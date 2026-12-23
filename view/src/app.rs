use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};
use zenith_core::assets::AssetServer;
use zenith_core::frame::{FrameClock, FrameStats};
use zenith_core::glam::UVec2;
use zenith_core::gpu::GpuError;
use zenith_core::input::InputState;
use zenith_core::quality::{AdapterProfile, FrameSample, Governor, Recipe};
use zenith_core::scene::{RenderCx, RenderTarget, Scene, SceneInit, UpdateCx};
use zenith_core::surface::{RenderSurface, SurfaceAlpha, SurfaceError};
use zenith_core::{Gpu, ZenithError, wgpu};
use zenith_headless::{FileAssets, default_asset_root};

use crate::input::Pointing;

const TITLE_EVERY_MS: f64 = 500.0;
const DIGITS: [KeyCode; 9] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
];

#[derive(Debug, thiserror::Error)]
pub enum ViewError {
    #[error("the window system failed: {0}")]
    EventLoop(#[from] winit::error::EventLoopError),
    #[error("opening a window failed: {0}")]
    Window(#[from] winit::error::OsError),
    #[error("the window gave no surface to draw on: {0}")]
    Surface(#[from] wgpu::CreateSurfaceError),
    #[error(transparent)]
    Present(#[from] SurfaceError),
    #[error(transparent)]
    Gpu(#[from] GpuError),
    #[error(transparent)]
    Zenith(#[from] ZenithError),
}

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub title: String,
    pub size: (u32, u32),
    pub scenes: Vec<String>,
    pub commands: Vec<(String, Vec<f32>)>,
}

impl View {
    pub fn new(title: &str) -> Self {
        Self {
            title: title.to_owned(),
            size: (1280, 720),
            scenes: vec![title.to_owned()],
            commands: Vec::new(),
        }
    }
}

pub fn show<S: Scene>(
    title: &str,
    mut create: impl FnMut(&mut SceneInit<'_>) -> Result<S, ZenithError>,
) -> Result<(), ViewError> {
    run(View::new(title), |_, init| create(init))
}

pub fn run<S: Scene>(
    view: View,
    create: impl FnMut(&str, &mut SceneInit<'_>) -> Result<S, ZenithError>,
) -> Result<(), ViewError> {
    let mut app = App {
        view,
        create,
        stage: None,
        failure: None,
    };
    EventLoop::new()?.run_app(&mut app)?;
    app.failure.map_or(Ok(()), Err)
}

struct App<S, F> {
    view: View,
    create: F,
    stage: Option<Stage<S>>,
    failure: Option<ViewError>,
}

struct Stage<S> {
    window: Arc<Window>,
    gpu: Gpu,
    surface: RenderSurface,
    assets: AssetServer,
    scene: S,
    index: usize,
    input: InputState,
    pointing: Pointing,
    clock: FrameClock,
    stats: FrameStats,
    governor: Governor,
    recipe: Recipe,
    started: Instant,
    titled_ms: f64,
    frames: u32,
}

fn pixels(window: &Window) -> UVec2 {
    let size = window.inner_size();
    UVec2::new(size.width, size.height).max(UVec2::ONE)
}

impl<S, F> App<S, F>
where
    S: Scene,
    F: FnMut(&str, &mut SceneInit<'_>) -> Result<S, ZenithError>,
{
    fn open(&mut self, events: &ActiveEventLoop) -> Result<Stage<S>, ViewError> {
        let (width, height) = self.view.size;
        let window = Arc::new(
            events.create_window(
                Window::default_attributes()
                    .with_title(&self.view.title)
                    .with_inner_size(LogicalSize::new(width, height)),
            )?,
        );
        let instance = Gpu::native_instance();
        let surface = instance.create_surface(Arc::clone(&window))?;
        let gpu = pollster::block_on(Gpu::request(instance, Some(&surface)))?;
        let size = pixels(&window);
        let surface = RenderSurface::new(&gpu, surface, size, SurfaceAlpha::Opaque)?;
        let mut assets = AssetServer::new(&gpu, Box::new(FileAssets::new(default_asset_root())));
        let mut scene = (self.create)(
            self.view.scenes.first().map_or("", String::as_str),
            &mut SceneInit {
                gpu: &gpu,
                assets: &mut assets,
                output_format: surface.format(),
            },
        )?;
        for (name, arguments) in &self.view.commands {
            scene.command(name, arguments)?;
        }
        let level = AdapterProfile::of(gpu.info(), gpu.limits()).first_level(size.x * size.y);
        let recipe = scene.set_quality(level);
        window.request_redraw();
        Ok(Stage {
            window,
            gpu,
            surface,
            assets,
            scene,
            index: 0,
            input: InputState::default(),
            pointing: Pointing::default(),
            clock: FrameClock::default(),
            stats: FrameStats::default(),
            governor: Governor::new(level),
            recipe,
            started: Instant::now(),
            titled_ms: 0.0,
            frames: 0,
        })
    }

    fn switch(&mut self, index: usize) -> Result<(), ViewError> {
        let (Some(stage), Some(name)) = (self.stage.as_mut(), self.view.scenes.get(index)) else {
            return Ok(());
        };
        if stage.index == index {
            return Ok(());
        }
        let scope = stage.assets.begin_scope();
        stage.scene = (self.create)(
            name,
            &mut SceneInit {
                gpu: &stage.gpu,
                assets: &mut stage.assets,
                output_format: stage.surface.format(),
            },
        )?;
        stage.assets.release_before(scope);
        stage.index = index;
        stage.stats = FrameStats::default();
        stage.recipe = stage.scene.set_quality(stage.governor.level());
        stage.governor.restart();
        Ok(())
    }

    fn fail(&mut self, events: &ActiveEventLoop, result: Result<(), ViewError>) {
        if let Err(error) = result {
            self.failure = Some(error);
            events.exit();
        }
    }
}

impl<S: Scene> Stage<S> {
    fn draw(&mut self) -> Result<(), ViewError> {
        let began = Instant::now();
        self.gpu.check().map_err(ZenithError::from)?;
        let now_ms = self.started.elapsed().as_secs_f64() * 1000.0;
        let time = self.clock.tick_paced(now_ms, self.governor.pace_ms());
        let size = pixels(&self.window);
        self.surface.resize(&self.gpu, size);
        self.assets.poll(&self.gpu).map_err(ZenithError::from)?;
        self.scene.update(&mut UpdateCx {
            gpu: &self.gpu,
            time,
            input: &self.input,
            assets: &mut self.assets,
            output_extent: size,
        })?;
        self.input.end_frame();
        let Some(frame) = self.surface.acquire(&self.gpu)? else {
            return Ok(());
        };
        let ratio = self.window.scale_factor() as f32;
        self.scene.render(&mut RenderCx {
            gpu: &self.gpu,
            time,
            output: RenderTarget {
                view: &frame.view,
                format: self.surface.format(),
                extent: size,
            },
            render_scale: self.recipe.render_scale(ratio, self.scene.at_rest()),
            assets: &self.assets,
            stats: &mut self.stats,
        })?;
        frame.present(&self.gpu);
        self.frames += 1;
        self.stats.record_frame(
            self.clock.interval_ms(),
            began.elapsed().as_secs_f32() * 1000.0,
        );
        let gpu_ms = self.stats.take_gpu_mean();
        if self.scene.at_rest() {
            self.governor.rest();
        } else if let Some(level) = self.governor.observe(FrameSample { now_ms, gpu_ms }) {
            self.recipe = self.scene.set_quality(level);
        }
        self.name_window(now_ms, size);
        Ok(())
    }

    fn name_window(&mut self, now_ms: f64, size: UVec2) {
        let elapsed = now_ms - self.titled_ms;
        if elapsed < TITLE_EVERY_MS {
            return;
        }
        let rate = f64::from(self.frames) * 1000.0 / elapsed;
        let gpu = self
            .stats
            .gpu_ms
            .percentile(0.5)
            .map_or(String::new(), |ms| format!(" · {ms:.2} ms GPU"));
        self.window.set_title(&format!(
            "{} · {}x{} · {rate:.0} fps{gpu} · {}",
            self.scene.name(),
            size.x,
            size.y,
            self.governor.level().name()
        ));
        self.titled_ms = now_ms;
        self.frames = 0;
    }
}

impl<S, F> ApplicationHandler for App<S, F>
where
    S: Scene,
    F: FnMut(&str, &mut SceneInit<'_>) -> Result<S, ZenithError>,
{
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.stage.is_none() {
            match self.open(events) {
                Ok(stage) => self.stage = Some(stage),
                Err(error) => self.fail(events, Err(error)),
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _window: WindowId, event: WindowEvent) {
        if let Some(stage) = self.stage.as_mut() {
            stage.pointing.feed(&mut stage.input, &event);
        }
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if event.physical_key == PhysicalKey::Code(KeyCode::Escape) {
                    events.exit();
                } else if let Some(index) = DIGITS
                    .iter()
                    .position(|digit| event.physical_key == PhysicalKey::Code(*digit))
                {
                    let switched = self.switch(index);
                    self.fail(events, switched);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(stage) = self.stage.as_mut() {
                    let drawn = stage.draw();
                    stage.window.request_redraw();
                    self.fail(events, drawn);
                }
            }
            _ => {}
        }
    }
}
