use zenith_core::Gpu;
use zenith_core::graph::{
    Graph, Pass, PassCx, PassError, PassHandle, PassIo, ResizeCx, TargetDesc, TargetId,
};
use zenith_core::shader;
use zenith_core::texture::memory::TrackedBuffer;

use crate::common::{self, Getter, Resolution};
use crate::stage::{Binding, Stage, StageDesc};

const SOURCE: &str = include_str!("motion_blur.wgsl");
const VELOCITY: &str = "@group(1) @binding(2) var velocity: texture_2d<f32>;\nfn object_motion(coord: vec2i) -> vec2f { return textureLoad(velocity, coord, 0).xy; }";
const NO_VELOCITY: &str = "fn object_motion(coord: vec2i) -> vec2f { return vec2f(0.0); }";

pub(crate) fn shader_parts(velocity: bool) -> [&'static str; 4] {
    [
        shader::GLOBALS,
        shader::FULLSCREEN,
        if velocity { VELOCITY } else { NO_VELOCITY },
        SOURCE,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionBlurSettings {
    pub shutter: f32,
    pub max_blur: f32,
    pub samples: u32,
}

impl Default for MotionBlurSettings {
    fn default() -> Self {
        Self {
            shutter: 0.5,
            max_blur: 0.03,
            samples: 12,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionBlurInputs {
    pub color: TargetId,
    pub depth: TargetId,
    pub velocity: Option<TargetId>,
    pub resolution: Resolution,
}

#[derive(Debug)]
pub struct MotionBlurOutput<W> {
    pub pass: PassHandle<MotionBlur<W>>,
    pub color: TargetId,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    shutter: f32,
    max_px: f32,
    samples: f32,
    pad: f32,
    color_size: [f32; 2],
    depth_size: [f32; 2],
}

#[derive(Debug)]
pub struct MotionBlur<W> {
    settings: Getter<W, MotionBlurSettings>,
    inputs: MotionBlurInputs,
    params: TrackedBuffer,
    stage: Stage,
    sizes: ([f32; 2], [f32; 2]),
}

impl<W: 'static> MotionBlur<W> {
    pub fn add(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        inputs: MotionBlurInputs,
        settings: Getter<W, MotionBlurSettings>,
    ) -> MotionBlurOutput<W> {
        let color = graph.transient(TargetDesc::new(
            "motion_blur.color",
            gpu.hdr_format(),
            inputs.resolution.size(1.0),
        ));
        let params = common::uniform::<Params>(gpu, "motion_blur.params");
        let mut reads = vec![
            Binding::Color(0, inputs.color),
            Binding::Depth(1, inputs.depth),
        ];
        if let Some(velocity) = inputs.velocity {
            reads.push(Binding::Color(2, velocity));
        }
        let stage = Stage::new(
            gpu,
            StageDesc {
                label: "motion_blur",
                shader: &shader_parts(inputs.velocity.is_some()),
                entry: "motion_blur",
                reads,
                writes: vec![color],
                formats: &[gpu.hdr_format()],
            },
            (*params).clone(),
        );
        let pass = graph.add_pass(Self {
            settings,
            inputs,
            params,
            stage,
            sizes: ([1.0; 2], [1.0; 2]),
        });
        MotionBlurOutput { pass, color }
    }
}

impl<W: 'static> Pass<W> for MotionBlur<W> {
    fn name(&self) -> &'static str {
        self.stage.label
    }

    fn declare(&self, io: &mut PassIo) {
        self.stage.declare(io);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.sizes = (
            common::extent_of(cx.targets, self.inputs.color),
            common::extent_of(cx.targets, self.inputs.depth),
        );
        self.stage.resize(cx)
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let settings = (self.settings)(world);
        let (color_size, depth_size) = self.sizes;
        let params = Params {
            shutter: settings.shutter.clamp(0.0, 1.0),
            max_px: (settings.max_blur * color_size[1]).max(0.0),
            samples: settings.samples.clamp(2, 32) as f32,
            pad: 0.0,
            color_size,
            depth_size,
        };
        common::write(cx.gpu, &self.params, &params);
        self.stage.draw(cx)
    }
}
