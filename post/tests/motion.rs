#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;

use zenith_core::camera::{Camera, CameraHistory, DEPTH_CLEAR};
use zenith_core::glam::{Quat, UVec2};
use zenith_core::graph::{
    ColorLoad, DepthLoad, Graph, Pass, PassCx, PassError, PassIo, TargetDesc, TargetId, TargetSize,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::scene::{RenderCx, Scene, UpdateCx};
use zenith_core::{Gpu, ZenithError, shader, wgpu};
use zenith_headless::{Headless, OUTPUT_FORMAT, RgbaImage, compare};
use zenith_post::{
    FinishSettings, MotionBlurSettings, PostStack, TaaSettings, Tonemapper, VELOCITY_FORMAT,
};

const STRIPES: &str = "
struct Laid { @location(0) color: vec4f, @location(1) velocity: vec2f, @builtin(frag_depth) depth: f32 }
@fragment fn stripes(in: FullscreenOut) -> Laid {
    let light = f32((u32(in.position.x) / 6u + u32(in.position.y) / 9u) % 2u);
    return Laid(vec4f(vec3f(0.1 + 0.6 * light), 1.0), vec2f(0.0), 0.02);
}";

#[derive(Debug)]
struct Stripes {
    color: TargetId,
    velocity: TargetId,
    depth: TargetId,
    pipeline: RenderPipeline,
}

impl Pass<()> for Stripes {
    fn name(&self) -> &'static str {
        "stripes"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.color, ColorLoad::Clear(wgpu::Color::BLACK))
            .color(self.velocity, ColorLoad::Clear(wgpu::Color::TRANSPARENT))
            .depth(self.depth, DepthLoad::Clear(DEPTH_CLEAR));
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &()) -> Result<(), PassError> {
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.fullscreen();
        Ok(())
    }
}

fn stripes_pipeline(gpu: &Gpu) -> RenderPipeline {
    let module = shader::module(
        gpu,
        "stripes",
        &[shader::GLOBALS, shader::FULLSCREEN, STRIPES],
    );
    let targets = [gpu.hdr_format(), VELOCITY_FORMAT].map(|format| Some(format.into()));
    gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("stripes"),
        layout: Some(&shader::pipeline_layout(gpu, "stripes", &[])),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some(shader::FULLSCREEN_ENTRY),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(shader::reverse_z_depth(true)),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("stripes"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[derive(Debug)]
struct Held {
    graph: Graph<()>,
    camera: Camera,
    history: CameraHistory,
    turn: f32,
}

impl Held {
    fn new(gpu: &Gpu, turn: f32) -> Result<Self, ZenithError> {
        let mut graph = Graph::new(gpu, OUTPUT_FORMAT);
        let render = TargetSize::Render(1.0);
        let color = graph.transient(TargetDesc::new("color", gpu.hdr_format(), render));
        let velocity = graph.transient(TargetDesc::new("velocity", VELOCITY_FORMAT, render));
        let depth = graph.transient(TargetDesc::depth("depth", render));
        graph.add_pass(Stripes {
            color,
            velocity,
            depth,
            pipeline: stripes_pipeline(gpu),
        });
        PostStack::new(color, |(): &()| FinishSettings {
            tonemapper: Tonemapper::Clamp,
            dither: false,
            ..FinishSettings::default()
        })
        .depth(depth)
        .velocity(velocity)
        .taa(|(): &()| TaaSettings::default())
        .motion_blur(|(): &()| MotionBlurSettings::default())
        .add(&mut graph, gpu)?;
        Ok(Self {
            graph,
            camera: Camera::default(),
            history: CameraHistory::default(),
            turn,
        })
    }
}

impl Scene for Held {
    fn name(&self) -> &'static str {
        "held"
    }

    fn update(&mut self, _cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        self.camera.rotation *= Quat::from_rotation_y(self.turn);
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        let (camera, history) = (&self.camera, &mut self.history);
        let (time, scale) = (cx.time, cx.render_scale);
        self.graph.render(cx, &(), |extent| {
            history.uniform(camera, extent, time, scale)
        })?;
        Ok(())
    }
}

fn picture(turn: f32) -> Result<RgbaImage, Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = Held::new(headless.gpu(), turn)?;
    let target = headless.offscreen(UVec2::new(320, 180));
    for _ in 0..12 {
        headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    }
    Ok(headless.read(&target)?)
}

#[test]
fn what_keeps_pace_with_a_turning_camera_stays_as_sharp_as_under_a_still_one()
-> Result<(), Box<dyn Error>> {
    let (comparison, _) = compare(&picture(0.03)?, &picture(0.0)?, 2);
    assert!(comparison.differing_share < 1e-3, "{comparison:?}");
    Ok(())
}
