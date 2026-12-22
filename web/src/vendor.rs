use js_sys::{Object, Promise, Reflect};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsError, JsValue};
use wasm_bindgen_futures::JsFuture;

use zenith_core::wgpu;

use crate::assets::describe;
use crate::options::Power;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["navigator", "gpu"], js_name = requestAdapter)]
    fn request_adapter(options: &Object) -> Promise;

    #[wasm_bindgen(js_name = GPUAdapter)]
    type BrowserAdapter;
    #[wasm_bindgen(method, getter)]
    fn info(this: &BrowserAdapter) -> BrowserAdapterInfo;

    #[wasm_bindgen(js_name = GPUAdapterInfo)]
    type BrowserAdapterInfo;
    #[wasm_bindgen(method, getter)]
    fn vendor(this: &BrowserAdapterInfo) -> String;

    #[wasm_bindgen(thread_local_v2, js_namespace = GPUTextureUsage, js_name = TRANSIENT_ATTACHMENT)]
    static TRANSIENT_ATTACHMENT: Option<u32>;
}

pub(crate) fn keeps_attachments_in_tiles(vendor: &str) -> bool {
    vendor == "apple"
        && TRANSIENT_ATTACHMENT
            .with(|bit| *bit == Some(wgpu::TextureUsages::TRANSIENT_ATTACHMENT.bits()))
}

pub(crate) fn request_vendor(power: Power) -> Result<JsFuture, JsError> {
    let options = Object::new();
    Reflect::set(
        &options,
        &JsValue::from_str("powerPreference"),
        &JsValue::from_str(power.name()),
    )
    .map_err(|error| JsError::new(&describe(&error)))?;
    Ok(JsFuture::from(request_adapter(&options)))
}

pub(crate) async fn adapter_vendor(request: JsFuture) -> Result<String, JsError> {
    let adapter = request
        .await
        .map_err(|error| {
            JsError::new(&format!(
                "navigator.gpu.requestAdapter: {}",
                describe(&error)
            ))
        })?
        .dyn_into::<BrowserAdapter>()
        .map_err(|value| {
            JsError::new(&format!(
                "navigator.gpu.requestAdapter gave {} after wgpu got an adapter",
                describe(&value)
            ))
        })?;
    Ok(adapter.info().vendor())
}
