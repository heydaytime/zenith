use std::cell::RefCell;
use std::rc::{Rc, Weak};

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{
    AddEventListenerOptions, Event, EventTarget, HtmlCanvasElement, KeyboardEvent, PointerEvent,
    WheelEvent,
};
use zenith_core::glam::Vec2;
use zenith_core::input::{InputState, Key, PointerKind};

use crate::runtime::{InputLog, Runtime};

const WHEEL_LINE_PIXELS: f32 = 16.0;
const WHEEL_PAGE_PIXELS: f32 = 800.0;
const TRACKPAD_PINCH_PER_PIXEL: f32 = 0.01;

#[derive(Debug)]
struct Listener {
    target: EventTarget,
    kind: &'static str,
    closure: Closure<dyn FnMut(Event)>,
}

#[derive(Debug)]
pub(crate) struct Listeners {
    attached: Vec<Listener>,
}

impl Drop for Listeners {
    fn drop(&mut self) {
        for listener in &self.attached {
            let _removed = listener.target.remove_event_listener_with_callback(
                listener.kind,
                listener.closure.as_ref().unchecked_ref(),
            );
        }
    }
}

fn canvas_position(canvas: &HtmlCanvasElement, event: &PointerEvent) -> Vec2 {
    let css = Vec2::new(event.offset_x() as f32, event.offset_y() as f32);
    let client = Vec2::new(
        canvas.client_width().max(1) as f32,
        canvas.client_height().max(1) as f32,
    );
    let pixels = Vec2::new(canvas.width() as f32, canvas.height() as f32);
    css * pixels / client
}

fn pointer_kind(event: &PointerEvent) -> PointerKind {
    match event.pointer_type().as_str() {
        "touch" => PointerKind::Touch,
        "pen" => PointerKind::Pen,
        _ => PointerKind::Mouse,
    }
}

fn wheel_pixels(event: &WheelEvent) -> f32 {
    let delta = event.delta_y() as f32;
    match event.delta_mode() {
        WheelEvent::DOM_DELTA_LINE => delta * WHEEL_LINE_PIXELS,
        WheelEvent::DOM_DELTA_PAGE => delta * WHEEL_PAGE_PIXELS,
        _ => delta,
    }
}

fn with_input(
    runtime: &Weak<RefCell<Runtime>>,
    apply: impl FnOnce(&mut InputState, &mut InputLog, &HtmlCanvasElement),
) {
    if let Some(runtime) = runtime.upgrade()
        && let Ok(mut runtime) = runtime.try_borrow_mut()
    {
        let runtime = &mut *runtime;
        apply(&mut runtime.input, &mut runtime.input_log, &runtime.canvas);
    }
}

impl Listeners {
    pub(crate) fn attach(
        runtime: &Rc<RefCell<Runtime>>,
        canvas: &HtmlCanvasElement,
        window: &web_sys::Window,
    ) -> Result<Self, wasm_bindgen::JsValue> {
        let mut listeners = Self {
            attached: Vec::with_capacity(12),
        };
        let canvas_target: &EventTarget = canvas;
        let window_target: &EventTarget = window;
        let weak = Rc::downgrade(runtime);

        listeners.add(canvas_target, "pointerdown", false, {
            let weak = weak.clone();
            move |event| {
                if let Some(event) = event.dyn_ref::<PointerEvent>() {
                    with_input(&weak, |input, log, canvas| {
                        log.pointer_downs += 1;
                        if pointer_kind(event) == PointerKind::Touch {
                            log.touch_pointers += 1;
                        }
                        let _captured = canvas.set_pointer_capture(event.pointer_id());
                        input.pointer_down(
                            event.pointer_id(),
                            pointer_kind(event),
                            canvas_position(canvas, event),
                            u32::from(event.buttons()),
                        );
                    });
                }
            }
        })?;
        listeners.add(canvas_target, "pointermove", false, {
            let weak = weak.clone();
            move |event| {
                if let Some(event) = event.dyn_ref::<PointerEvent>() {
                    with_input(&weak, |input, log, canvas| {
                        log.pointer_moves += 1;
                        let before = input.pinch_ratio();
                        input.pointer_move(
                            event.pointer_id(),
                            canvas_position(canvas, event),
                            u32::from(event.buttons()),
                        );
                        log.pinch_log += (input.pinch_ratio() / before).ln();
                    });
                }
            }
        })?;
        for kind in ["pointerup", "pointercancel", "lostpointercapture"] {
            listeners.add(canvas_target, kind, false, {
                let weak = weak.clone();
                move |event| {
                    if let Some(event) = event.dyn_ref::<PointerEvent>() {
                        with_input(&weak, |input, log, _| {
                            log.pointer_ups += 1;
                            input.pointer_up(event.pointer_id());
                        });
                    }
                }
            })?;
        }
        listeners.add(canvas_target, "wheel", true, {
            let weak = weak.clone();
            move |event| {
                if let Some(event) = event.dyn_ref::<WheelEvent>() {
                    event.prevent_default();
                    let pixels = wheel_pixels(event);
                    with_input(&weak, |input, log, _| {
                        if event.ctrl_key() {
                            let factor = (-pixels * TRACKPAD_PINCH_PER_PIXEL).exp();
                            log.pinch_log += factor.ln();
                            input.pinch_by(factor);
                        } else {
                            log.wheel_pixels += pixels;
                            input.wheel(pixels);
                        }
                    });
                }
            }
        })?;
        for kind in [
            "touchstart",
            "touchmove",
            "gesturestart",
            "gesturechange",
            "contextmenu",
        ] {
            listeners.add(canvas_target, kind, true, |event: Event| {
                event.prevent_default();
            })?;
        }
        listeners.add(window_target, "keydown", false, {
            let weak = weak.clone();
            move |event| {
                if let Some(event) = event.dyn_ref::<KeyboardEvent>()
                    && let Some(key) = Key::from_code(&event.code())
                {
                    with_input(&weak, |input, log, _| {
                        if !input.is_down(key) {
                            log.keys_pressed += 1;
                        }
                        input.key_down(key);
                    });
                }
            }
        })?;
        listeners.add(window_target, "keyup", false, {
            let weak = weak.clone();
            move |event| {
                if let Some(event) = event.dyn_ref::<KeyboardEvent>()
                    && let Some(key) = Key::from_code(&event.code())
                {
                    with_input(&weak, |input, _, _| input.key_up(key));
                }
            }
        })?;
        listeners.add(window_target, "blur", false, move |_| {
            with_input(&weak, |input, _, _| input.release_all());
        })?;
        Ok(listeners)
    }

    fn add(
        &mut self,
        target: &EventTarget,
        kind: &'static str,
        cancels: bool,
        handler: impl FnMut(Event) + 'static,
    ) -> Result<(), wasm_bindgen::JsValue> {
        let closure = Closure::<dyn FnMut(Event)>::new(handler);
        let options = AddEventListenerOptions::new();
        options.set_passive(!cancels);
        target.add_event_listener_with_callback_and_add_event_listener_options(
            kind,
            closure.as_ref().unchecked_ref(),
            &options,
        )?;
        self.attached.push(Listener {
            target: target.clone(),
            kind,
            closure,
        });
        Ok(())
    }
}
