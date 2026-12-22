#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;

use zenith_core::camera::CameraUniform;
use zenith_core::frame::MAX_TIMED_PASSES;
use zenith_core::glam::UVec2;
use zenith_core::gpu::GpuFault;
use zenith_core::graph::{
    ByParity, ColorLoad, Graph, GraphError, History, Pass, PassCx, PassError, PassHandle, PassIo,
    PassKind, ResizeCx, TargetDesc, TargetId, TargetSize,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::scene::{RenderCx, Scene, UpdateCx};
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, ZenithError, shader, wgpu};
use zenith_headless::{Headless, HeadlessError, OUTPUT_FORMAT};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const WRITE: &str = "@group(1) @binding(0) var<uniform> value: vec4f;\n@fragment fn main(in: FullscreenOut) -> @location(0) vec4f { return value; }";
const READ: &str = "@group(1) @binding(0) var history: texture_2d<f32>;\n@fragment fn main(in: FullscreenOut) -> @location(0) vec4f { return textureLoad(history, vec2i(0), 0); }";

fn pipeline(
    gpu: &Gpu,
    source: &str,
    entry: wgpu::BindGroupLayoutEntry,
) -> (wgpu::BindGroupLayout, RenderPipeline) {
    let layout = gpu
        .device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("test"),
            entries: &[entry],
        });
    let pipeline_layout = shader::pipeline_layout(gpu, "test", &[&layout]);
    let module = shader::module(gpu, "test", &[shader::GLOBALS, shader::FULLSCREEN, source]);
    let pipeline = shader::fullscreen_pipeline(
        gpu,
        &shader::FullscreenPipeline {
            label: "test",
            layout: &pipeline_layout,
            module: &module,
            fragment_entry: "main",
            formats: &[FORMAT],
            blend: None,
        },
    );
    (layout, pipeline)
}

#[derive(Debug)]
struct WriteFrame {
    history: History,
    pipeline: RenderPipeline,
    value: TrackedBuffer,
    group: wgpu::BindGroup,
    frame: u8,
}

impl WriteFrame {
    fn new(gpu: &Gpu, history: History) -> Self {
        let visibility = wgpu::ShaderStages::FRAGMENT;
        let (layout, pipeline) = pipeline(gpu, WRITE, shader::uniform_entry(0, visibility));
        let value = gpu.buffer(
            "test.value",
            16,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            MemoryCategory::Buffers,
        );
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("test.value"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: value.as_entire_binding(),
            }],
        });
        Self {
            history,
            pipeline,
            value,
            group,
            frame: 0,
        }
    }
}

impl Pass<()> for WriteFrame {
    fn name(&self) -> &'static str {
        "write"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.history.current, ColorLoad::Clear(wgpu::Color::BLACK));
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &()) -> Result<(), PassError> {
        let red = f32::from(self.frame) / 255.0;
        let bytes: Vec<u8> = [red, 0.0, 0.0, 1.0]
            .iter()
            .flat_map(|channel| channel.to_le_bytes())
            .collect();
        cx.gpu.queue.write_buffer(&self.value, 0, &bytes);
        self.frame += 1;
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, &self.group, &[]);
        raster.fullscreen();
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Binding {
    ByParity,
    ResizeView,
    TargetsView,
}

#[derive(Debug)]
struct ReadPrevious {
    history: History,
    binding: Binding,
    layout: wgpu::BindGroupLayout,
    pipeline: RenderPipeline,
    groups: Option<ByParity<wgpu::BindGroup>>,
}

impl ReadPrevious {
    fn new(gpu: &Gpu, history: History, binding: Binding) -> Self {
        let (layout, pipeline) = pipeline(
            gpu,
            READ,
            shader::texture_entry(0, wgpu::ShaderStages::FRAGMENT),
        );
        Self {
            history,
            binding,
            layout,
            pipeline,
            groups: None,
        }
    }

    fn group(&self, gpu: &Gpu, view: &wgpu::TextureView) -> wgpu::BindGroup {
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("test.history"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            }],
        })
    }
}

impl Pass<()> for ReadPrevious {
    fn name(&self) -> &'static str {
        "read"
    }

    fn declare(&self, io: &mut PassIo) {
        io.output(ColorLoad::Clear(wgpu::Color::BLACK))
            .sample(self.history.previous);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let previous = self.history.previous;
        match self.binding {
            Binding::ByParity => {
                self.groups =
                    Some(cx.by_parity(|targets| Ok(self.group(cx.gpu, targets.view(previous))))?);
            }
            Binding::ResizeView => {
                self.group(cx.gpu, cx.view(previous)?);
            }
            Binding::TargetsView => {
                self.group(cx.gpu, cx.targets.view(previous));
            }
        }
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &()) -> Result<(), PassError> {
        let Some(groups) = &self.groups else {
            return Err(cx.fail("no bind groups"));
        };
        let group = groups.get(cx.targets);
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.fullscreen();
        Ok(())
    }
}

#[derive(Debug)]
struct ComputeInRaster;

impl Pass<()> for ComputeInRaster {
    fn name(&self) -> &'static str {
        "mistyped"
    }

    fn declare(&self, io: &mut PassIo) {
        io.output(ColorLoad::Clear(wgpu::Color::BLACK));
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &()) -> Result<(), PassError> {
        cx.compute()?;
        Ok(())
    }
}

#[derive(Debug)]
struct HoldTarget {
    target: TargetId,
    held: Vec<wgpu::TextureView>,
}

impl Pass<()> for HoldTarget {
    fn name(&self) -> &'static str {
        "hold"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.target, ColorLoad::Clear(wgpu::Color::BLACK));
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.held.push(cx.targets.view(self.target).clone());
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &()) -> Result<(), PassError> {
        cx.raster()?;
        Ok(())
    }
}

#[derive(Debug)]
struct ClearOutput;

impl Pass<()> for ClearOutput {
    fn name(&self) -> &'static str {
        "clear"
    }

    fn declare(&self, io: &mut PassIo) {
        io.output(ColorLoad::Clear(wgpu::Color::BLACK));
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &()) -> Result<(), PassError> {
        cx.raster()?;
        Ok(())
    }
}

#[derive(Debug)]
struct GraphScene(Graph<()>);

impl Scene for GraphScene {
    fn name(&self) -> &'static str {
        "graph"
    }

    fn update(&mut self, _cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        self.0
            .render(cx, &(), |_| <CameraUniform as bytemuck::Zeroable>::zeroed())?;
        Ok(())
    }
}

fn history_scene(gpu: &Gpu, binding: Binding) -> GraphScene {
    sized_history_scene(gpu, binding, TargetSize::Fixed(1, 1))
}

fn sized_history_scene(gpu: &Gpu, binding: Binding, size: TargetSize) -> GraphScene {
    let mut graph = Graph::new(gpu, OUTPUT_FORMAT);
    let history = graph.history(TargetDesc::new("test.history", FORMAT, size));
    graph.add_pass(WriteFrame::new(gpu, history));
    graph.add_pass(ReadPrevious::new(gpu, history, binding));
    GraphScene(graph)
}

fn zenith_error(result: Result<f64, HeadlessError>) -> Result<ZenithError, Box<dyn Error>> {
    match result {
        Err(HeadlessError::Zenith(error)) => Ok(error),
        other => Err(format!("expected a Zenith error, got {other:?}").into()),
    }
}

#[test]
fn a_pass_reads_the_previous_frame_through_by_parity_groups() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = history_scene(headless.gpu(), Binding::ByParity);
    let target = headless.offscreen(UVec2::new(2, 2));
    let mut seen = Vec::new();
    for _ in 0..6 {
        headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
        seen.push(headless.read(&target)?.pixels[0]);
    }
    assert_eq!(seen, [0, 0, 1, 2, 3, 4]);
    Ok(())
}

#[test]
fn a_render_scale_change_keeps_only_history_whose_extent_is_unchanged() -> Result<(), Box<dyn Error>>
{
    let scales = [1.0, 1.0, 1.0, 0.5, 0.5, 0.5];
    let cases = [
        (TargetSize::Fixed(1, 1), [0, 0, 1, 2, 3, 4]),
        (TargetSize::Render(1.0), [0, 0, 1, 0, 3, 4]),
    ];
    for (size, expected) in cases {
        let mut headless = Headless::new()?;
        let mut scene = sized_history_scene(headless.gpu(), Binding::ByParity, size);
        let target = headless.offscreen(UVec2::new(2, 2));
        let mut seen = Vec::new();
        for scale in scales {
            headless.frame(&mut scene, &target, 1.0 / 60.0, scale)?;
            seen.push(headless.read(&target)?.pixels[0]);
        }
        assert_eq!(seen, expected, "{size:?}");
    }
    Ok(())
}

fn live_textures(gpu: &Gpu) -> Result<isize, wgpu::PollError> {
    gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
    Ok(wgpu::Device::get_internal_counters(&gpu.device)
        .hal
        .textures
        .read())
}

fn hold_target(gpu: &Gpu, size: TargetSize) -> (GraphScene, PassHandle<HoldTarget>) {
    let mut graph = Graph::new(gpu, OUTPUT_FORMAT);
    let target = graph.transient(TargetDesc::new("test.target", FORMAT, size));
    let handle = graph.add_pass(HoldTarget {
        target,
        held: Vec::new(),
    });
    graph.add_pass(ClearOutput);
    (GraphScene(graph), handle)
}

#[test]
fn a_render_scale_change_keeps_a_target_whose_extent_is_unchanged() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let (mut scene, handle) = hold_target(headless.gpu(), TargetSize::Output(1.0));
    let target = headless.offscreen(UVec2::new(64, 64));
    for scale in [1.0, 0.5, 1.0, 0.5] {
        headless.frame(&mut scene, &target, 1.0 / 60.0, scale)?;
    }
    let held = &scene.0.pass_mut(handle)?.held;
    assert_eq!(held.len(), 4);
    assert!(held.iter().all(|view| *view == held[0]));
    Ok(())
}

#[test]
fn a_replaced_target_is_freed_while_something_still_refers_to_it() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let (mut scene, handle) = hold_target(headless.gpu(), TargetSize::Render(1.0));
    let target = headless.offscreen(UVec2::new(64, 64));
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    let first = live_textures(headless.gpu())?;
    for scale in [0.5, 1.0, 0.5, 1.0] {
        headless.frame(&mut scene, &target, 1.0 / 60.0, scale)?;
    }
    assert_eq!(scene.0.pass_mut(handle)?.held.len(), 5);
    assert_eq!(live_textures(headless.gpu())?, first);
    Ok(())
}

#[test]
fn a_single_view_of_a_history_target_in_resize_fails_and_names_the_fix()
-> Result<(), Box<dyn Error>> {
    for binding in [Binding::ResizeView, Binding::TargetsView] {
        let mut headless = Headless::new()?;
        let mut scene = history_scene(headless.gpu(), binding);
        let target = headless.offscreen(UVec2::new(2, 2));
        let error = zenith_error(headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0))?;
        assert!(
            matches!(
                error,
                ZenithError::Pass(PassError::HistoryView {
                    pass: "read",
                    target: "test.history"
                })
            ),
            "{binding:?}: {error}"
        );
        assert!(error.to_string().contains("ResizeCx::by_parity"));
    }
    Ok(())
}

#[test]
fn a_graph_without_passes_fails_to_build() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = GraphScene(Graph::new(headless.gpu(), OUTPUT_FORMAT));
    let target = headless.offscreen(UVec2::new(2, 2));
    let error = zenith_error(headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0))?;
    assert!(
        matches!(error, ZenithError::Graph(GraphError::OutputNeverWritten)),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_graph_refuses_an_output_of_another_format() -> Result<(), Box<dyn Error>> {
    const BGRA: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
    let mut headless = Headless::new()?;
    let mut scene = GraphScene(Graph::new(headless.gpu(), BGRA));
    let target = headless.offscreen(UVec2::new(2, 2));
    let error = zenith_error(headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0))?;
    assert!(
        matches!(
            error,
            ZenithError::Graph(GraphError::OutputFormat {
                made: BGRA,
                given: OUTPUT_FORMAT
            })
        ),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_lost_device_fails_the_next_frame() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = history_scene(headless.gpu(), Binding::ByParity);
    let target = headless.offscreen(UVec2::new(2, 2));
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    headless.gpu().device.destroy();
    let error = zenith_error(headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0))?;
    assert!(
        matches!(error, ZenithError::Fault(GpuFault::DeviceLost { .. })),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_pass_asking_for_the_wrong_recorder_fails() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut graph = Graph::new(headless.gpu(), OUTPUT_FORMAT);
    graph.add_pass(ComputeInRaster);
    let mut scene = GraphScene(graph);
    let target = headless.offscreen(UVec2::new(2, 2));
    let error = zenith_error(headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0))?;
    assert!(
        matches!(
            error,
            ZenithError::Pass(PassError::WrongKind {
                pass: "mistyped",
                expected: PassKind::Compute,
                actual: PassKind::Raster
            })
        ),
        "{error}"
    );
    Ok(())
}

#[test]
fn more_passes_than_the_timer_holds_fail_to_build() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut graph = Graph::new(headless.gpu(), OUTPUT_FORMAT);
    for _ in 0..=MAX_TIMED_PASSES {
        graph.add_pass(ComputeInRaster);
    }
    let mut scene = GraphScene(graph);
    let target = headless.offscreen(UVec2::new(2, 2));
    let error = zenith_error(headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0))?;
    assert!(
        matches!(
            error,
            ZenithError::Graph(GraphError::TooManyPasses { count, max: MAX_TIMED_PASSES })
                if count == MAX_TIMED_PASSES + 1
        ),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_handle_from_another_graph_is_rejected() -> Result<(), Box<dyn Error>> {
    let headless = Headless::new()?;
    let mut first = Graph::<()>::new(headless.gpu(), OUTPUT_FORMAT);
    let mut second = Graph::<()>::new(headless.gpu(), OUTPUT_FORMAT);
    let handle = first.add_pass(ComputeInRaster);
    second.add_pass(ComputeInRaster);
    assert!(first.pass_mut(handle).is_ok());
    assert!(matches!(
        second.pass_mut(handle),
        Err(GraphError::ForeignHandle)
    ));
    Ok(())
}
