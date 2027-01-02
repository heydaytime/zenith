#![expect(
    clippy::disallowed_methods,
    reason = "every other pipeline is created here"
)]

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::atomic::Ordering;

use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use super::{ComputePipeline, Pipeline, RenderPipeline, queue};
use crate::Gpu;
use crate::gpu::GpuFault;

#[derive(Clone, Copy)]
struct Methods {
    create: &'static str,
    create_async: &'static str,
}

const RENDER: Methods = Methods {
    create: "createRenderPipeline",
    create_async: "createRenderPipelineAsync",
};
const COMPUTE: Methods = Methods {
    create: "createComputePipeline",
    create_async: "createComputePipelineAsync",
};

struct Intercepted<T> {
    made: T,
    descriptor: JsValue,
}

fn intercept<T>(
    device: &wgpu::Device,
    method: &'static str,
    answer: JsValue,
    call: impl FnOnce(&wgpu::Device) -> T,
) -> Result<Intercepted<T>, JsValue> {
    let target = browser_device(device)?;
    let method = JsValue::from_str(method);
    let asked = Rc::new(RefCell::new(JsValue::UNDEFINED));
    let heard = Rc::clone(&asked);
    let stand_in = Closure::<dyn FnMut(JsValue) -> JsValue>::new(move |descriptor| {
        heard.replace(descriptor);
        answer.clone()
    });
    Reflect::set(&target, &method, stand_in.as_ref())?;
    let made = call(device);
    Reflect::delete_property(&target, &method)?;
    Ok(Intercepted {
        made,
        descriptor: asked.take(),
    })
}

fn browser_device(device: &wgpu::Device) -> Result<Object, JsValue> {
    let device = device
        .as_webgpu()
        .ok_or_else(|| JsValue::from_str("the GPU device is not a WebGPU device"))?;
    Ok(JsValue::from(device.clone()).unchecked_into())
}

fn start(
    device: &wgpu::Device,
    methods: Methods,
    descriptor: &JsValue,
) -> Result<Promise, JsValue> {
    let target = browser_device(device)?;
    Reflect::get(&target, &JsValue::from_str(methods.create_async))?
        .dyn_into::<Function>()?
        .call1(&target, descriptor)?
        .dyn_into()
}

fn compile<T: 'static>(
    gpu: &Gpu,
    label: Option<&str>,
    methods: Methods,
    request: impl FnOnce(&wgpu::Device) -> T,
    adopt: impl FnOnce(&wgpu::Device) -> T + 'static,
) -> Pipeline<T> {
    let pipeline = Pipeline::new(label, OnceCell::new());
    let asked = intercept(&gpu.device, methods.create, Object::new().into(), request);
    gpu.compiling.fetch_add(1, Ordering::Relaxed);
    let (gpu, slot) = (gpu.clone(), pipeline.clone());
    queue::push(async move {
        let compiled = async {
            let descriptor = asked?.descriptor;
            let compiled = JsFuture::from(start(&gpu.device, methods, &descriptor)?).await?;
            Ok(intercept(&gpu.device, methods.create, compiled, adopt)?.made)
        }
        .await;
        match compiled {
            Ok(compiled) => {
                let _first = slot.0.compiled.set(compiled);
            }
            Err(error) => gpu.record(GpuFault::Pipeline {
                label: slot.0.label.clone(),
                message: describe(&error),
            }),
        }
        gpu.compiling.fetch_sub(1, Ordering::Relaxed);
    });
    pipeline
}

fn describe(error: &JsValue) -> String {
    error.dyn_ref::<js_sys::Error>().map_or_else(
        || format!("{error:?}"),
        |error| String::from(error.message()),
    )
}

impl Gpu {
    pub fn render_pipeline(&self, desc: &wgpu::RenderPipelineDescriptor<'_>) -> RenderPipeline {
        let module = desc.vertex.module.clone();
        compile(
            self,
            desc.label,
            RENDER,
            |device| device.create_render_pipeline(desc),
            move |device| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: None,
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: None,
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: None,
                    multiview_mask: None,
                    cache: None,
                })
            },
        )
    }

    pub fn render_pipelines<T>(
        &self,
        wanted: &[T],
        describe: impl Fn(&T, &mut dyn FnMut(&wgpu::RenderPipelineDescriptor<'_>)),
    ) -> Vec<RenderPipeline> {
        let mut made = Vec::with_capacity(wanted.len());
        for item in wanted {
            describe(item, &mut |desc| made.push(self.render_pipeline(desc)));
        }
        made
    }

    pub fn compute_pipeline(&self, desc: &wgpu::ComputePipelineDescriptor<'_>) -> ComputePipeline {
        let module = desc.module.clone();
        compile(
            self,
            desc.label,
            COMPUTE,
            |device| device.create_compute_pipeline(desc),
            move |device| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: None,
                    layout: None,
                    module: &module,
                    entry_point: None,
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                })
            },
        )
    }
}
