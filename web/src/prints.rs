use js_sys::{Array, Function, Object, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::OffscreenCanvas;
use zenith_core::{Gpu, wgpu};

#[derive(Debug)]
pub(crate) struct PrintCopy {
    queue: JsValue,
    copy: Function,
    source: Object,
    destination: Object,
    origin: Array,
    size: Array,
}

fn set(target: &Object, key: &str, value: &JsValue) -> Result<(), JsValue> {
    Reflect::set(target, &JsValue::from_str(key), value).map(drop)
}

impl PrintCopy {
    pub(crate) fn new(gpu: &Gpu) -> Result<Self, JsValue> {
        let queue = JsValue::from(
            gpu.queue
                .as_webgpu()
                .ok_or_else(|| JsValue::from_str("the queue is not a WebGPU queue"))?
                .clone(),
        );
        let copy = Reflect::get(&queue, &JsValue::from_str("copyExternalImageToTexture"))?
            .dyn_into::<Function>()?;
        let source = Object::new();
        set(&source, "flipY", &JsValue::FALSE)?;
        let destination = Object::new();
        set(&destination, "mipLevel", &JsValue::from(0))?;
        set(&destination, "colorSpace", &JsValue::from_str("srgb"))?;
        let origin = Array::of2(&JsValue::from(0), &JsValue::from(0));
        set(&destination, "origin", &origin)?;
        Ok(Self {
            queue,
            copy,
            source,
            destination,
            origin,
            size: Array::of2(&JsValue::from(0), &JsValue::from(0)),
        })
    }

    pub(crate) fn copy(
        &self,
        canvas: &OffscreenCanvas,
        texture: &wgpu::Texture,
        [left, top]: [u32; 2],
        premultiplied: bool,
    ) -> Result<(), JsValue> {
        let texture = texture
            .as_webgpu()
            .ok_or_else(|| JsValue::from_str("the texture is not a WebGPU texture"))?;
        set(&self.source, "source", canvas)?;
        set(&self.destination, "texture", texture)?;
        set(
            &self.destination,
            "premultipliedAlpha",
            &JsValue::from_bool(premultiplied),
        )?;
        self.origin.set(0, JsValue::from(left));
        self.origin.set(1, JsValue::from(top));
        self.size.set(0, JsValue::from(canvas.width()));
        self.size.set(1, JsValue::from(canvas.height()));
        let copied = self
            .copy
            .call3(&self.queue, &self.source, &self.destination, &self.size);
        set(&self.source, "source", &JsValue::NULL)?;
        set(&self.destination, "texture", &JsValue::NULL)?;
        copied.map(drop)
    }
}
