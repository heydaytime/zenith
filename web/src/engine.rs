use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsError, JsValue};
use web_sys::{HtmlCanvasElement, OffscreenCanvas, Window};
use zenith_core::assets::{
    AssetServer, LoadState, TextureHandle, TextureOptions, create_asset_texture,
};
use zenith_core::frame::{FrameClock, FrameStats};
use zenith_core::glam::UVec2;
use zenith_core::gpu::GpuFault;
use zenith_core::input::InputState;
use zenith_core::quality::{AdapterProfile, Governor, Quality, QualityMode};
use zenith_core::scene::{Scene, SceneInit};
use zenith_core::surface::RenderSurface;
use zenith_core::{Gpu, wgpu};
use zenith_scenes::{AnyScene, names};

use crate::assets::{Handoff, WebAssets, describe};
use crate::listeners::Listeners;
use crate::observers::Observers;
use crate::options::{EngineOptions, Options, Power};
use crate::prints::PrintCopy;
use crate::runtime::{DEFAULT_MAX_PIXELS, InputLog, MAX_LOAD, Runtime, Sizing};
use crate::stats::Stats;
use crate::vendor::{adapter_vendor, keeps_attachments_in_tiles, request_vendor};

fn js_error(error: impl std::fmt::Display) -> JsError {
    JsError::new(&error.to_string())
}

#[derive(Debug)]
pub(crate) struct Animation {
    window: Window,
    runtime: Rc<RefCell<Runtime>>,
    callback: Closure<dyn FnMut(f64)>,
    handle: Cell<Option<i32>>,
    running: Cell<bool>,
    document_visible: Cell<bool>,
    on_screen: Cell<bool>,
    failure: RefCell<Option<String>>,
    on_error: RefCell<Option<js_sys::Function>>,
    on_frame: RefCell<Option<js_sys::Function>>,
}

impl Drop for Animation {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _cancelled = self.window.cancel_animation_frame(handle);
        }
        if let Ok(runtime) = self.runtime.try_borrow() {
            runtime.gpu.device.destroy();
        }
    }
}

impl Animation {
    fn new(window: Window, runtime: Rc<RefCell<Runtime>>) -> Rc<Self> {
        Rc::new_cyclic(|weak: &Weak<Self>| {
            let weak = weak.clone();
            Self {
                window,
                runtime,
                callback: Closure::<dyn FnMut(f64)>::new(move |now: f64| {
                    if let Some(animation) = weak.upgrade() {
                        animation.tick(now);
                    }
                }),
                handle: Cell::new(None),
                running: Cell::new(false),
                document_visible: Cell::new(true),
                on_screen: Cell::new(true),
                failure: RefCell::new(None),
                on_error: RefCell::new(None),
                on_frame: RefCell::new(None),
            }
        })
    }

    fn tick(&self, now: f64) {
        self.handle.set(None);
        if !self.running.get()
            || !self.visible()
            || self.run(now).is_err()
            || self.failure.borrow().is_some()
        {
            return;
        }
        self.schedule();
        let callback = self.on_frame.borrow().clone();
        if let Some(callback) = callback
            && let Err(error) = callback.call1(&JsValue::NULL, &JsValue::from_f64(now))
        {
            self.fail(&format!("the frame callback threw: {error:?}"));
        }
    }

    fn visible(&self) -> bool {
        self.document_visible.get() && self.on_screen.get()
    }

    pub(crate) fn paused(&self) -> bool {
        self.running.get() && !self.visible()
    }

    fn schedule(&self) {
        if self.handle.get().is_some() || !self.running.get() || !self.visible() {
            return;
        }
        match self
            .window
            .request_animation_frame(self.callback.as_ref().unchecked_ref())
        {
            Ok(handle) => self.handle.set(Some(handle)),
            Err(error) => self.fail(&format!("requestAnimationFrame failed: {error:?}")),
        }
    }

    fn halt(&self) {
        if let Some(handle) = self.handle.take() {
            let _cancelled = self.window.cancel_animation_frame(handle);
        }
        if let Ok(mut runtime) = self.runtime.try_borrow_mut() {
            runtime.pause();
        }
    }

    fn cancel(&self) {
        self.running.set(false);
        self.halt();
    }

    fn update_visibility(&self, was_visible: bool) {
        match (was_visible, self.visible()) {
            (true, false) => self.halt(),
            (false, true) => self.schedule(),
            _ => {}
        }
    }

    pub(crate) fn set_document_visible(&self, visible: bool) {
        let was = self.visible();
        self.document_visible.set(visible);
        self.update_visibility(was);
    }

    pub(crate) fn set_on_screen(&self, on_screen: bool) {
        let was = self.visible();
        self.on_screen.set(on_screen);
        self.update_visibility(was);
    }

    pub(crate) fn observe_size(&self, size: UVec2) {
        let changed = match self.runtime.try_borrow_mut() {
            Ok(mut runtime) => {
                runtime.sizing.observed = Some(size);
                runtime.sizing.fixed.is_none() && runtime.surface.size() != size
            }
            Err(_) => false,
        };
        if !changed || !self.running.get() || !self.visible() || self.failure.borrow().is_some() {
            return;
        }
        let result = match self.runtime.try_borrow_mut() {
            Ok(mut runtime) => runtime.redraw(),
            Err(_) => return,
        };
        if let Err(error) = result {
            self.fail(&error.to_string());
        }
    }

    fn run(&self, now: f64) -> Result<(), JsError> {
        if let Some(message) = self.failure.borrow().as_deref() {
            return Err(JsError::new(message));
        }
        let result = {
            let mut runtime = self
                .runtime
                .try_borrow_mut()
                .map_err(|_| JsError::new("a frame is already being rendered"))?;
            runtime.frame(now)
        };
        let Err(error) = result else { return Ok(()) };
        self.fail(&error.to_string());
        if self.on_error.borrow().is_some() {
            Ok(())
        } else {
            Err(js_error(error))
        }
    }

    fn fail(&self, message: &str) {
        if self.failure.borrow().is_some() {
            return;
        }
        self.cancel();
        *self.failure.borrow_mut() = Some(message.to_owned());
        let callback = self.on_error.borrow().clone();
        if let Some(callback) = callback {
            let message = JsValue::from_str(message);
            wasm_bindgen_futures::spawn_local(async move {
                let _returned = callback.call1(&JsValue::NULL, &message);
            });
        }
    }
}

fn watch_loss(device: &wgpu::webgpu::GpuDevice, animation: Weak<Animation>) {
    let lost = Closure::once(move |info: JsValue| {
        let field = |name| {
            js_sys::Reflect::get(&info, &JsValue::from_str(name))
                .ok()
                .and_then(|value| value.as_string())
                .unwrap_or_default()
        };
        let fault = GpuFault::DeviceLost {
            reason: field("reason"),
            message: field("message"),
        };
        if let Some(animation) = animation.upgrade() {
            animation.fail(&fault.to_string());
        }
    });
    let promise: js_sys::Promise = device.lost().unchecked_into();
    let _chained = promise.then(&lost);
    lost.forget();
}

#[wasm_bindgen]
#[derive(Debug)]
pub struct Engine {
    _observers: Observers,
    _listeners: Option<Listeners>,
    animation: Rc<Animation>,
    probes: Vec<TextureHandle>,
    prints: PrintCopy,
    handoff: Rc<RefCell<Handoff>>,
    power: Power,
}

#[wasm_bindgen]
impl Engine {
    pub async fn create(
        canvas: HtmlCanvasElement,
        options: EngineOptions,
    ) -> Result<Engine, JsError> {
        let Options {
            scene,
            mounts,
            power,
            alpha,
            input,
            size,
        } = Options::parse(&options).map_err(js_error)?;
        let window = web_sys::window().ok_or_else(|| JsError::new("no window"))?;
        let performance = window
            .performance()
            .ok_or_else(|| JsError::new("no performance clock"))?;
        let vendor = request_vendor(power)?;
        let instance = Gpu::web_instance();
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
            .map_err(js_error)?;
        let gpu = Gpu::request_with_power(instance, Some(&surface), power.wgpu())
            .await
            .map_err(js_error)?;
        let vendor = adapter_vendor(vendor).await?;
        let gpu = gpu.with_memoryless_attachments(keeps_attachments_in_tiles(&vendor));
        let prints = PrintCopy::new(&gpu).map_err(|error| {
            JsError::new(&format!(
                "the WebGPU queue gave no copyExternalImageToTexture: {}",
                describe(&error)
            ))
        })?;
        let sizing = Sizing {
            fixed: None,
            observed: size,
            max_pixels: DEFAULT_MAX_PIXELS,
        };
        let size = sizing.pixel_size(&window, &canvas, gpu.limits().max_texture_dimension_2d);
        canvas.set_width(size.x);
        canvas.set_height(size.y);
        let surface = RenderSurface::new(&gpu, surface, size, alpha).map_err(js_error)?;
        let device = gpu
            .device
            .as_webgpu()
            .ok_or_else(|| JsError::new("the GPU device is not a WebGPU device"))?
            .clone();
        let handoff = Rc::new(RefCell::new(Handoff::default()));
        let backend = WebAssets::new(window.clone(), mounts, Rc::clone(&handoff)).map_err(|error| {
            JsError::new(&format!(
                "the image decode worker could not start (a Content-Security-Policy must allow `worker-src blob:`): {error:?}"
            ))
        })?;
        let mut assets = AssetServer::new(&gpu, Box::new(backend));
        let mut scene = AnyScene::create(
            &scene,
            &mut SceneInit {
                gpu: &gpu,
                output_format: surface.format(),
                assets: &mut assets,
            },
        )
        .map_err(js_error)?;
        let first = AdapterProfile {
            name: &vendor,
            ..AdapterProfile::of(gpu.info(), gpu.limits())
        }
        .first_level(size.x * size.y);
        let recipe = scene.set_quality(first);
        let pipelines = gpu.compiling();
        let runtime = Rc::new(RefCell::new(Runtime {
            gpu,
            surface,
            canvas: canvas.clone(),
            window: window.clone(),
            performance,
            assets,
            scene,
            compiled: false,
            pipelines,
            input: InputState::default(),
            input_log: InputLog::default(),
            clock: FrameClock::default(),
            stats: FrameStats::default(),
            governor: Governor::new(first),
            recipe,
            sizing,
            frames: 0,
            load: 1,
            paused_ms: 0.0,
            last_now_ms: None,
            resuming: false,
        }));
        let listeners = input
            .then(|| Listeners::attach(&runtime, &canvas, &window))
            .transpose()
            .map_err(|error| JsError::new(&format!("attaching listeners failed: {error:?}")))?;
        let animation = Animation::new(window.clone(), runtime);
        watch_loss(&device, Rc::downgrade(&animation));
        let observers = Observers::attach(&Rc::downgrade(&animation), &canvas, &window)
            .map_err(|error| JsError::new(&format!("attaching observers failed: {error:?}")))?;
        Ok(Self {
            _observers: observers,
            _listeners: listeners,
            animation,
            probes: Vec::new(),
            prints,
            handoff,
            power,
        })
    }

    pub fn start(&self) {
        if self.animation.failure.borrow().is_some() {
            return;
        }
        self.animation.running.set(true);
        self.animation.schedule();
    }

    pub fn stop(&self) {
        self.animation.cancel();
    }

    #[wasm_bindgen(getter)]
    pub fn running(&self) -> bool {
        self.animation.running.get()
    }

    #[wasm_bindgen(getter)]
    pub fn paused(&self) -> bool {
        self.animation.paused()
    }

    pub fn frame(&self, now_ms: f64) -> Result<(), JsError> {
        self.animation.run(now_ms)
    }

    fn runtime(&self) -> Result<std::cell::RefMut<'_, Runtime>, JsError> {
        self.animation
            .runtime
            .try_borrow_mut()
            .map_err(|_| JsError::new("the engine is rendering a frame"))
    }

    pub fn set_scene(&self, name: &str) -> Result<(), JsError> {
        self.runtime()?.set_scene(name).map_err(js_error)
    }

    pub fn command(&self, command: &str, arguments: &[f32]) -> Result<(), JsError> {
        self.runtime()?
            .scene
            .command(command, arguments)
            .map_err(js_error)
    }

    pub fn print(&self, slot: u32, source: &OffscreenCanvas) -> Result<(), JsError> {
        let mut runtime = self.runtime()?;
        let Runtime {
            scene, assets, gpu, ..
        } = &mut *runtime;
        let prints = scene.prints();
        let (width, height) = (source.width(), source.height());
        let largest = gpu.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > largest || height > largest {
            return Err(JsError::new(&format!(
                "texture slot {slot} takes a print of 1 to {largest} pixels a side; the canvas is {width}x{height}"
            )));
        }
        let texture = create_asset_texture(
            gpu,
            &format!("print {slot}"),
            width,
            height,
            prints.options(),
        );
        self.prints
            .copy(source, &texture, [0, 0], prints.premultiplied())
            .map_err(|error| {
                JsError::new(&format!(
                    "copying the canvas into texture slot {slot} failed: {}",
                    describe(&error)
                ))
            })?;
        let path = self.handoff.borrow_mut().offer(texture);
        let bound = scene.bind_texture(assets, slot, &path).map_err(js_error);
        self.handoff.borrow_mut().withdraw();
        bound
    }

    pub fn unbind_texture(&self, slot: u32) -> Result<(), JsError> {
        let mut runtime = self.runtime()?;
        let Runtime { scene, assets, .. } = &mut *runtime;
        scene.unbind_texture(assets, slot).map_err(js_error)
    }

    #[wasm_bindgen(getter)]
    pub fn settled(&self) -> Result<bool, JsError> {
        Ok(self.runtime()?.scene.settled())
    }

    pub fn update_print(
        &self,
        slot: u32,
        source: &OffscreenCanvas,
        left: u32,
        top: u32,
    ) -> Result<bool, JsError> {
        let mut runtime = self.runtime()?;
        let Runtime {
            scene, assets, gpu, ..
        } = &mut *runtime;
        let handle = scene.bound_texture(slot).map_err(js_error)?;
        let premultiplied = scene.prints().premultiplied();
        let copied = assets
            .rewrite_texture(gpu, handle, |texture| {
                let (width, height) = (source.width(), source.height());
                let within = |start: u32, length: u32, side: u32| {
                    length > 0 && start.checked_add(length).is_some_and(|end| end <= side)
                };
                if !within(left, width, texture.width()) || !within(top, height, texture.height()) {
                    return Err(JsError::new(&format!(
                        "texture slot {slot} holds a {}x{} print; a {width}x{height} canvas does not fit it at {left},{top}",
                        texture.width(),
                        texture.height()
                    )));
                }
                self.prints
                    .copy(source, texture, [left, top], premultiplied)
                    .map_err(|error| {
                        JsError::new(&format!(
                            "copying the canvas into texture slot {slot} failed: {}",
                            describe(&error)
                        ))
                    })
            })
            .map_err(js_error)?;
        copied.map_or(Ok(false), |copied| copied.map(|()| true))
    }

    pub fn query(&self, query: &str, values: &mut [f32]) -> Result<u32, JsError> {
        let written = self
            .runtime()?
            .scene
            .query(query, values)
            .map_err(js_error)?;
        Ok(written as u32)
    }

    #[wasm_bindgen(getter)]
    pub fn ready(&self) -> Result<bool, JsError> {
        let runtime = self.runtime()?;
        let images = runtime.assets.image_stats();
        Ok(runtime.compiled
            && runtime.assets.pending() == 0
            && images.queued == 0
            && images.decoding == 0
            && images.decoded == 0
            && runtime.scene.ready())
    }

    #[wasm_bindgen(getter)]
    pub fn compiled(&self) -> Result<f32, JsError> {
        Ok(self.runtime()?.compiled_share())
    }

    #[wasm_bindgen(getter)]
    pub fn presentable(&self) -> Result<bool, JsError> {
        let presentable = {
            let runtime = self.runtime()?;
            runtime.compiled && runtime.scene.presentable()
        };
        Ok(presentable || self.ready()?)
    }

    #[wasm_bindgen(getter)]
    pub fn scene(&self) -> Result<String, JsError> {
        Ok(self.runtime()?.scene.name().to_owned())
    }

    #[wasm_bindgen(getter)]
    pub fn scenes(&self) -> Vec<String> {
        names().into_iter().map(str::to_owned).collect()
    }

    pub fn set_error_callback(&self, callback: js_sys::Function) {
        *self.animation.on_error.borrow_mut() = Some(callback);
    }

    pub fn set_frame_callback(&self, callback: js_sys::Function) {
        *self.animation.on_frame.borrow_mut() = Some(callback);
    }

    pub fn clear_frame_callback(&self) {
        *self.animation.on_frame.borrow_mut() = None;
    }

    pub fn set_max_pixels(&self, max_pixels: u32) -> Result<(), JsError> {
        self.runtime()?.sizing.max_pixels = max_pixels.max(1);
        Ok(())
    }

    pub fn set_fixed_size(&self, width: u32, height: u32) -> Result<(), JsError> {
        self.runtime()?.sizing.fixed = Some(UVec2::new(width, height).max(UVec2::ONE));
        Ok(())
    }

    pub fn clear_fixed_size(&self) -> Result<(), JsError> {
        self.runtime()?.sizing.fixed = None;
        Ok(())
    }

    pub fn set_quality(&self, mode: &str) -> Result<(), JsError> {
        let mode = QualityMode::parse(mode).ok_or_else(|| {
            JsError::new(&format!(
                "quality must be auto, {}; got `{mode}`",
                Quality::NAMES
            ))
        })?;
        self.runtime()?.set_quality(mode);
        Ok(())
    }

    pub fn set_load(&self, frames_per_refresh: u32) -> Result<(), JsError> {
        if !(1..=MAX_LOAD).contains(&frames_per_refresh) {
            return Err(JsError::new(&format!(
                "frames per refresh must be within 1..={MAX_LOAD}, got {frames_per_refresh}"
            )));
        }
        self.runtime()?.load = frames_per_refresh;
        Ok(())
    }

    #[wasm_bindgen(getter)]
    pub fn load(&self) -> Result<u32, JsError> {
        Ok(self.runtime()?.load)
    }

    pub fn reset_stats(&self) -> Result<(), JsError> {
        self.runtime()?.reset_stats();
        Ok(())
    }

    pub fn stats(&self) -> Result<Stats, JsError> {
        Ok(Stats::capture(&*self.runtime()?))
    }

    #[wasm_bindgen(getter)]
    pub fn power_preference(&self) -> String {
        self.power.name().to_owned()
    }

    #[wasm_bindgen(getter)]
    pub fn failure(&self) -> Option<String> {
        self.animation.failure.borrow().clone()
    }

    #[wasm_bindgen(getter)]
    pub fn device_lost(&self) -> Result<bool, JsError> {
        Ok(matches!(
            self.runtime()?.gpu.check(),
            Err(GpuFault::DeviceLost { .. })
        ))
    }

    pub fn lose_device(&self) -> Result<(), JsError> {
        self.runtime()?.gpu.device.destroy();
        Ok(())
    }

    pub fn work_done(&self) -> Result<js_sys::Promise, JsError> {
        let queue = self.runtime()?.gpu.queue.clone();
        Ok(js_sys::Promise::new(&mut |resolve, _reject| {
            queue.on_submitted_work_done(move || {
                let _resolved = resolve.call0(&JsValue::NULL);
            });
        }))
    }

    pub fn input_log(&self, values: &mut [f32]) -> Result<u32, JsError> {
        Ok(self.runtime()?.input_log.write(values) as u32)
    }

    pub fn load_texture(&mut self, path: &str) -> Result<u32, JsError> {
        let handle = self
            .runtime()?
            .assets
            .load_texture(path, TextureOptions::COLOR);
        self.probes.push(handle);
        Ok(self.probes.len() as u32 - 1)
    }

    fn probe(&self, probe: u32) -> Result<TextureHandle, JsError> {
        self.probes
            .get(probe as usize)
            .copied()
            .ok_or_else(|| JsError::new(&format!("no texture probe {probe}")))
    }

    pub fn texture_state(&self, probe: u32) -> Result<String, JsError> {
        let handle = self.probe(probe)?;
        let runtime = self.runtime()?;
        Ok(match runtime.assets.texture_state(handle) {
            LoadState::Pending => "pending".to_owned(),
            LoadState::Ready => {
                let texture = runtime.assets.texture(handle).texture();
                format!("ready {}x{}", texture.width(), texture.height())
            }
            LoadState::Failed => format!(
                "failed: {}",
                runtime
                    .assets
                    .error(handle.id())
                    .map_or_else(String::new, ToString::to_string)
            ),
        })
    }
}
