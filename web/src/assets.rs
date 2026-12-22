use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Array, Object, Reflect, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, BlobPropertyBag, ErrorEvent, ImageBitmap, MessageEvent, Response, Url, Window, Worker,
};
use zenith_core::Gpu;
use zenith_core::assets::{
    AssetBackend, AssetError, AssetId, AssetPayload, Completion, DecodeId, Decoded, ImageDest,
    ImageSize, ImageSource, RequestKind, TextureOptions, create_asset_texture,
};
use zenith_core::texture::memory::TrackedTexture;
use zenith_core::wgpu;

use crate::mounts::{MountError, Mounts};
const UPLOAD_PIXELS_PER_FRAME: u64 = 4_500_000;

const DECODER: &str = r#"const textures = new Set();
const download = async (url, streamed) => {
  while (streamed && textures.size > 0) await Promise.allSettled(textures);
  const response = await fetch(url, { priority: streamed ? "low" : "high" });
  return { response, blob: await response.blob() };
};
self.onmessage = async (event) => {
  const { id, url, base, bytes, mime, streamed } = event.data;
  let blob;
  if (url === undefined) {
    blob = new Blob([bytes], { type: mime });
  } else {
    const downloading = download(new URL(url, base), streamed);
    if (!streamed) textures.add(downloading);
    try {
      const answer = await downloading;
      if (!answer.response.ok) {
        self.postMessage({ id, status: answer.response.status });
        return;
      }
      blob = answer.blob;
    } catch (error) {
      self.postMessage({ id, io: String(error) });
      return;
    } finally {
      textures.delete(downloading);
    }
  }
  try {
    const bitmap = await createImageBitmap(blob, { colorSpaceConversion: "none", premultiplyAlpha: "none" });
    self.postMessage({ id, bitmap }, [bitmap]);
  } catch (error) {
    self.postMessage({ id, decode: String(error) });
  }
};
"#;

#[derive(Debug)]
enum Arrival {
    Bytes(Vec<u8>),
    Bitmap(ImageBitmap, TextureOptions),
    Texture(TrackedTexture),
}

#[derive(Debug)]
struct Landed {
    id: AssetId,
    path: String,
    result: Result<Arrival, AssetError>,
}

#[derive(Debug)]
struct BitmapLanded {
    id: DecodeId,
    result: Result<ImageBitmap, AssetError>,
}

#[derive(Clone, Copy, Debug)]
enum Wanted {
    Texture(AssetId, TextureOptions),
    Image(DecodeId),
}

#[derive(Debug)]
struct Waiting {
    token: u32,
    path: String,
    wanted: Wanted,
}

#[derive(Debug, Default)]
struct Inbox {
    waiting: Vec<Waiting>,
    landed: Vec<Landed>,
    bitmaps: Vec<BitmapLanded>,
    stopped: Option<String>,
}

impl Inbox {
    fn deliver(&mut self, path: String, wanted: Wanted, result: Result<ImageBitmap, AssetError>) {
        match wanted {
            Wanted::Texture(id, options) => self.landed.push(Landed {
                id,
                path,
                result: result.map(|bitmap| Arrival::Bitmap(bitmap, options)),
            }),
            Wanted::Image(id) => self.bitmaps.push(BitmapLanded { id, result }),
        }
    }

    fn answer(&mut self, data: &JsValue) {
        let field = |key: &str| Reflect::get(data, &JsValue::from_str(key)).unwrap_or_default();
        let Some(index) = field("id").as_f64().and_then(|token| {
            let token = token as u32;
            self.waiting.iter().position(|entry| entry.token == token)
        }) else {
            return;
        };
        let Waiting { path, wanted, .. } = self.waiting.swap_remove(index);
        let result = field("bitmap").dyn_into::<ImageBitmap>().map_err(|_| {
            if let Some(status) = field("status").as_f64() {
                AssetError::Http {
                    path: path.clone(),
                    status: status as u16,
                }
            } else if let Some(message) = field("io").as_string() {
                AssetError::Io {
                    path: path.clone(),
                    message,
                }
            } else {
                AssetError::Decode {
                    path: path.clone(),
                    message: field("decode").as_string().unwrap_or_default(),
                }
            }
        });
        self.deliver(path, wanted, result);
    }

    fn stop(&mut self, message: String) {
        for Waiting { path, wanted, .. } in std::mem::take(&mut self.waiting) {
            let error = AssetError::Io {
                path: path.clone(),
                message: message.clone(),
            };
            self.deliver(path, wanted, Err(error));
        }
        self.stopped = Some(message);
    }
}

#[derive(Debug)]
enum Encoded {
    Url(String),
    Bytes(Vec<u8>, &'static str),
}

#[derive(Debug)]
struct Decoder {
    worker: Worker,
    script: String,
    base: String,
    next: u32,
    inbox: Rc<RefCell<Inbox>>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_error: Closure<dyn FnMut(ErrorEvent)>,
}

impl Decoder {
    fn new(window: &Window, inbox: Rc<RefCell<Inbox>>) -> Result<Self, JsValue> {
        let properties = BlobPropertyBag::new();
        properties.set_type("text/javascript");
        let script = Blob::new_with_str_sequence_and_options(
            &Array::of1(&JsValue::from_str(DECODER)),
            &properties,
        )?;
        let script = Url::create_object_url_with_blob(&script)?;
        let worker = Worker::new(&script).inspect_err(|_| {
            let _revoked = Url::revoke_object_url(&script);
        })?;
        let answers = Rc::clone(&inbox);
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            answers.borrow_mut().answer(&event.data());
        });
        worker.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        let failures = Rc::clone(&inbox);
        let on_error = Closure::<dyn FnMut(ErrorEvent)>::new(move |event: ErrorEvent| {
            failures.borrow_mut().stop(format!(
                "the image decode worker stopped: {}",
                event.message()
            ));
        });
        worker.set_onerror(Some(on_error.as_ref().unchecked_ref()));
        Ok(Self {
            worker,
            script,
            base: window.location().href()?,
            next: 0,
            inbox,
            _on_message: on_message,
            _on_error: on_error,
        })
    }

    fn post(&self, token: u32, wanted: Wanted, encoded: Encoded) -> Result<(), JsValue> {
        let message = Object::new();
        let set =
            |key: &str, value: &JsValue| Reflect::set(&message, &JsValue::from_str(key), value);
        set("id", &JsValue::from(token))?;
        set(
            "streamed",
            &JsValue::from_bool(matches!(wanted, Wanted::Image(_))),
        )?;
        match encoded {
            Encoded::Url(url) => {
                set("url", &JsValue::from_str(&url))?;
                set("base", &JsValue::from_str(&self.base))?;
                self.worker.post_message(&message)
            }
            Encoded::Bytes(bytes, mime) => {
                let buffer = Uint8Array::from(bytes.as_slice()).buffer();
                drop(bytes);
                set("bytes", &buffer)?;
                set("mime", &JsValue::from_str(mime))?;
                self.worker
                    .post_message_with_transfer(&message, &Array::of1(&buffer))
            }
        }
    }

    fn decode(&mut self, path: String, wanted: Wanted, encoded: Encoded) {
        let stopped = self.inbox.borrow().stopped.clone();
        let failure = stopped.or_else(|| {
            let token = self.next;
            self.next = self.next.wrapping_add(1);
            self.inbox.borrow_mut().waiting.push(Waiting {
                token,
                path: path.clone(),
                wanted,
            });
            let sent = self.post(token, wanted, encoded);
            sent.err().map(|error| {
                self.inbox
                    .borrow_mut()
                    .waiting
                    .retain(|entry| entry.token != token);
                format!(
                    "the image decode worker took no request: {}",
                    describe(&error)
                )
            })
        });
        if let Some(message) = failure {
            let error = AssetError::Io {
                path: path.clone(),
                message,
            };
            self.inbox.borrow_mut().deliver(path, wanted, Err(error));
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        self.worker.terminate();
        let _revoked = Url::revoke_object_url(&self.script);
    }
}

#[derive(Debug, Default)]
pub(crate) struct Handoff {
    printed: u32,
    offered: Option<(String, TrackedTexture)>,
}

impl Handoff {
    pub(crate) fn offer(&mut self, texture: TrackedTexture) -> String {
        self.printed = self.printed.wrapping_add(1);
        let path = format!("print:{}", self.printed);
        self.offered = Some((path.clone(), texture));
        path
    }

    pub(crate) fn withdraw(&mut self) {
        self.offered = None;
    }

    fn take(&mut self, path: &str) -> Option<TrackedTexture> {
        match self.offered.take() {
            Some((offered, texture)) if offered == path => Some(texture),
            other => {
                self.offered = other;
                None
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct WebAssets {
    window: Window,
    mounts: Mounts,
    handoff: Rc<RefCell<Handoff>>,
    decoder: Decoder,
    inbox: Rc<RefCell<Inbox>>,
    bitmaps: Vec<(DecodeId, ImageBitmap)>,
    discarded: Vec<DecodeId>,
}

impl WebAssets {
    pub(crate) fn new(
        window: Window,
        mounts: Mounts,
        handoff: Rc<RefCell<Handoff>>,
    ) -> Result<Self, JsValue> {
        let inbox = Rc::new(RefCell::new(Inbox::default()));
        Ok(Self {
            decoder: Decoder::new(&window, Rc::clone(&inbox))?,
            window,
            mounts,
            handoff,
            inbox,
            bitmaps: Vec::new(),
            discarded: Vec::new(),
        })
    }
}

pub(crate) fn describe(value: &JsValue) -> String {
    value.dyn_ref::<js_sys::Error>().map_or_else(
        || format!("{value:?}"),
        |error| String::from(error.message()),
    )
}

fn unmounted(path: &str, error: &MountError) -> AssetError {
    AssetError::Io {
        path: path.to_owned(),
        message: error.to_string(),
    }
}

async fn fetch_bytes(window: Window, path: String, url: String) -> Result<Arrival, AssetError> {
    let io = |value: JsValue| AssetError::Io {
        path: path.clone(),
        message: describe(&value),
    };
    let response: Response = JsFuture::from(window.fetch_with_str(&url))
        .await
        .map_err(io)?
        .dyn_into()
        .map_err(io)?;
    if !response.ok() {
        return Err(AssetError::Http {
            path: path.clone(),
            status: response.status(),
        });
    }
    let buffer = JsFuture::from(response.array_buffer().map_err(io)?)
        .await
        .map_err(io)?;
    Ok(Arrival::Bytes(Uint8Array::new(&buffer).to_vec()))
}

fn copy_bitmap(gpu: &Gpu, bitmap: &ImageBitmap, dest: ImageDest<'_>) {
    gpu.queue.copy_external_image_to_texture(
        &wgpu::CopyExternalImageSourceInfo {
            source: wgpu::ExternalImageSource::ImageBitmap(bitmap.clone()),
            origin: wgpu::Origin2d::ZERO,
            flip_y: false,
        },
        wgpu::CopyExternalImageDestInfo {
            texture: dest.texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: dest.origin[0],
                y: dest.origin[1],
                z: dest.layer,
            },
            aspect: wgpu::TextureAspect::All,
            color_space: wgpu::PredefinedColorSpace::Srgb,
            premultiplied_alpha: false,
        },
        wgpu::Extent3d {
            width: bitmap.width(),
            height: bitmap.height(),
            depth_or_array_layers: 1,
        },
    );
}

fn upload(gpu: &Gpu, path: &str, bitmap: &ImageBitmap, options: TextureOptions) -> AssetPayload {
    let texture = create_asset_texture(gpu, path, bitmap.width(), bitmap.height(), options);
    copy_bitmap(
        gpu,
        bitmap,
        ImageDest {
            texture: &texture,
            layer: 0,
            origin: [0, 0],
        },
    );
    bitmap.close();
    AssetPayload::Texture(texture)
}

impl WebAssets {
    fn decode_path(&mut self, path: String, wanted: Wanted) {
        match self.mounts.url(&path) {
            Ok(url) => self.decoder.decode(path, wanted, Encoded::Url(url)),
            Err(error) => {
                let error = unmounted(&path, &error);
                self.inbox.borrow_mut().deliver(path, wanted, Err(error));
            }
        }
    }
}

impl AssetBackend for WebAssets {
    fn request(&mut self, id: AssetId, path: &str, kind: RequestKind) {
        match kind {
            RequestKind::Texture(options) => {
                let handed = self.handoff.borrow_mut().take(path);
                match handed {
                    Some(texture) => self.inbox.borrow_mut().landed.push(Landed {
                        id,
                        path: path.to_owned(),
                        result: Ok(Arrival::Texture(texture)),
                    }),
                    None => self.decode_path(path.to_owned(), Wanted::Texture(id, options)),
                }
            }
            RequestKind::Bytes => {
                let path = path.to_owned();
                let inbox = Rc::clone(&self.inbox);
                match self.mounts.url(&path) {
                    Ok(url) => {
                        let window = self.window.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            let result = fetch_bytes(window, path.clone(), url).await;
                            inbox.borrow_mut().landed.push(Landed { id, path, result });
                        });
                    }
                    Err(error) => {
                        let result = Err(unmounted(&path, &error));
                        inbox.borrow_mut().landed.push(Landed { id, path, result });
                    }
                }
            }
        }
    }

    fn poll(&mut self, gpu: &Gpu, completed: &mut Vec<Completion>) {
        let mut inbox = self.inbox.borrow_mut();
        let mut spent = 0;
        let mut index = 0;
        while index < inbox.landed.len() {
            if let Ok(Arrival::Bitmap(bitmap, _)) = &inbox.landed[index].result {
                let pixels = u64::from(bitmap.width()) * u64::from(bitmap.height());
                if spent > 0 && spent + pixels > UPLOAD_PIXELS_PER_FRAME {
                    index += 1;
                    continue;
                }
                spent += pixels;
            }
            let landed = inbox.landed.remove(index);
            let result = landed.result.map(|arrival| match arrival {
                Arrival::Bytes(bytes) => AssetPayload::Bytes(bytes),
                Arrival::Bitmap(bitmap, options) => upload(gpu, &landed.path, &bitmap, options),
                Arrival::Texture(texture) => AssetPayload::Texture(texture),
            });
            completed.push(Completion {
                id: landed.id,
                result,
            });
        }
    }

    fn wait(&mut self, _gpu: &Gpu, _completed: &mut Vec<Completion>) -> Result<(), AssetError> {
        Err(AssetError::CannotBlock)
    }

    fn decode(&mut self, id: DecodeId, source: ImageSource) {
        match source {
            ImageSource::Path(path) => self.decode_path(path, Wanted::Image(id)),
            ImageSource::Bytes { label, bytes, mime } => {
                self.decoder
                    .decode(label, Wanted::Image(id), Encoded::Bytes(bytes, mime.mime()));
            }
        }
    }

    fn poll_decoded(&mut self, decoded: &mut Vec<Decoded>) {
        for landed in self.inbox.borrow_mut().bitmaps.drain(..) {
            if let Some(index) = self.discarded.iter().position(|id| *id == landed.id) {
                self.discarded.swap_remove(index);
                if let Ok(bitmap) = landed.result {
                    bitmap.close();
                }
                continue;
            }
            let result = landed.result.map(|bitmap| {
                let size = ImageSize {
                    width: bitmap.width(),
                    height: bitmap.height(),
                };
                self.bitmaps.push((landed.id, bitmap));
                size
            });
            decoded.push(Decoded {
                id: landed.id,
                result,
            });
        }
    }

    fn wait_decoded(&mut self, _decoded: &mut Vec<Decoded>) -> Result<(), AssetError> {
        Err(AssetError::CannotBlock)
    }

    fn upload_decoded(
        &mut self,
        gpu: &Gpu,
        id: DecodeId,
        dest: ImageDest<'_>,
    ) -> Result<(), AssetError> {
        let index = self
            .bitmaps
            .iter()
            .position(|(decoded, _)| *decoded == id)
            .ok_or(AssetError::Disconnected)?;
        let (_, bitmap) = self.bitmaps.swap_remove(index);
        copy_bitmap(gpu, &bitmap, dest);
        bitmap.close();
        Ok(())
    }

    fn discard_decoded(&mut self, id: DecodeId) {
        if let Some(index) = self.bitmaps.iter().position(|(decoded, _)| *decoded == id) {
            let (_, bitmap) = self.bitmaps.swap_remove(index);
            bitmap.close();
        } else {
            self.discarded.push(id);
        }
    }
}
