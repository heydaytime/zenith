use std::rc::Weak;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    Document, Event, HtmlCanvasElement, IntersectionObserver, IntersectionObserverEntry,
    ResizeObserver, ResizeObserverBoxOptions, ResizeObserverEntry, ResizeObserverOptions,
    ResizeObserverSize, VisibilityState, Window,
};
use zenith_core::glam::UVec2;

use crate::engine::Animation;

#[derive(Debug)]
pub(crate) struct Observers {
    document: Document,
    visibility: Closure<dyn FnMut(Event)>,
    intersection: IntersectionObserver,
    _intersection_callback: Closure<dyn FnMut(js_sys::Array)>,
    resize: ResizeObserver,
    _resize_callback: Closure<dyn FnMut(js_sys::Array)>,
}

impl Drop for Observers {
    fn drop(&mut self) {
        let _removed = self.document.remove_event_listener_with_callback(
            "visibilitychange",
            self.visibility.as_ref().unchecked_ref(),
        );
        self.intersection.disconnect();
        self.resize.disconnect();
    }
}

fn document_visible(document: &Document) -> bool {
    document.visibility_state() == VisibilityState::Visible
}

fn supports_device_pixel_box(window: &Window) -> bool {
    js_sys::Reflect::get(window, &JsValue::from_str("ResizeObserverEntry"))
        .and_then(|entry| js_sys::Reflect::get(&entry, &JsValue::from_str("prototype")))
        .and_then(|prototype| {
            js_sys::Reflect::has(&prototype, &JsValue::from_str("devicePixelContentBoxSize"))
        })
        .unwrap_or(false)
}

fn device_pixels(entry: &ResizeObserverEntry, window: &Window) -> UVec2 {
    let exact = js_sys::Reflect::get(entry, &JsValue::from_str("devicePixelContentBoxSize"))
        .ok()
        .filter(|value| !value.is_undefined() && !value.is_null())
        .map(|_| entry.device_pixel_content_box_size().get(0))
        .and_then(|size| size.dyn_into::<ResizeObserverSize>().ok());
    let (width, height) = exact.map_or_else(
        || {
            let rect = entry.content_rect();
            let ratio = window.device_pixel_ratio();
            (
                (rect.width() * ratio).round(),
                (rect.height() * ratio).round(),
            )
        },
        |size| (size.inline_size(), size.block_size()),
    );
    UVec2::new(width.max(1.0) as u32, height.max(1.0) as u32)
}

impl Observers {
    pub(crate) fn attach(
        animation: &Weak<Animation>,
        canvas: &HtmlCanvasElement,
        window: &Window,
    ) -> Result<Self, JsValue> {
        let document = window
            .document()
            .ok_or_else(|| JsValue::from_str("the window has no document"))?;
        let visibility = Closure::<dyn FnMut(Event)>::new({
            let animation = animation.clone();
            let document = document.clone();
            move |_event: Event| {
                if let Some(animation) = animation.upgrade() {
                    animation.set_document_visible(document_visible(&document));
                }
            }
        });
        document.add_event_listener_with_callback(
            "visibilitychange",
            visibility.as_ref().unchecked_ref(),
        )?;
        let intersection_callback = Closure::<dyn FnMut(js_sys::Array)>::new({
            let animation = animation.clone();
            move |entries: js_sys::Array| {
                let last = entries.get(entries.length().saturating_sub(1));
                if let (Some(animation), Ok(entry)) = (
                    animation.upgrade(),
                    last.dyn_into::<IntersectionObserverEntry>(),
                ) {
                    animation.set_on_screen(entry.is_intersecting());
                }
            }
        });
        let intersection =
            IntersectionObserver::new(intersection_callback.as_ref().unchecked_ref())?;
        intersection.observe(canvas);
        let resize_callback = Closure::<dyn FnMut(js_sys::Array)>::new({
            let animation = animation.clone();
            let window = window.clone();
            move |entries: js_sys::Array| {
                let last = entries.get(entries.length().saturating_sub(1));
                if let (Some(animation), Ok(entry)) =
                    (animation.upgrade(), last.dyn_into::<ResizeObserverEntry>())
                {
                    animation.observe_size(device_pixels(&entry, &window));
                }
            }
        });
        let resize = ResizeObserver::new(resize_callback.as_ref().unchecked_ref())?;
        if supports_device_pixel_box(window) {
            let options = ResizeObserverOptions::new();
            options.set_box(ResizeObserverBoxOptions::DevicePixelContentBox);
            resize.observe_with_options(canvas, &options);
        } else {
            resize.observe(canvas);
        }
        let observers = Self {
            document,
            visibility,
            intersection,
            _intersection_callback: intersection_callback,
            resize,
            _resize_callback: resize_callback,
        };
        if let Some(animation) = animation.upgrade() {
            animation.set_document_visible(document_visible(&observers.document));
        }
        Ok(observers)
    }
}
