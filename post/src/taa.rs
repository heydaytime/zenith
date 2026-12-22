use zenith_core::Gpu;
use zenith_core::graph::{
    ByParity, ColorLoad, Graph, History, Pass, PassCx, PassError, PassHandle, PassIo, ResizeCx,
    TargetDesc, TargetId, TargetSize,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::shader;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::wgpu;

use crate::common::{self, Bind, FRAGMENT, Getter, HISTORY_FORMAT};

const SOURCE: &str = include_str!("taa.wgsl");
const ALPHA: &str = include_str!("taa_alpha.wgsl");
const VELOCITY: &str = "@group(1) @binding(4) var velocity: texture_2d<f32>;\nfn object_motion(coord: vec2i) -> vec2f { return textureLoad(velocity, coord, 0).xy; }";
const NO_VELOCITY: &str = "fn object_motion(coord: vec2i) -> vec2f { return vec2f(0.0); }";
const SURFACES: &str =
    "fn surface_of(coord: vec2i) -> f32 { return textureLoad(velocity, coord, 0).z; }";
const NO_SURFACES: &str = "fn surface_of(coord: vec2i) -> f32 { return 0.0; }";

pub const VELOCITY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
pub const SURFACE_VELOCITY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const ALPHA_HISTORY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Velocity {
    pub target: TargetId,
    pub surfaces: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Motion {
    Camera,
    Objects,
    Surfaces,
}

impl Motion {
    fn of(velocity: Option<Velocity>) -> Self {
        match velocity {
            None => Self::Camera,
            Some(Velocity {
                surfaces: false, ..
            }) => Self::Objects,
            Some(Velocity { surfaces: true, .. }) => Self::Surfaces,
        }
    }
}

pub(crate) fn shader_parts(motion: Motion, alpha: bool) -> [&'static str; 7] {
    [
        shader::GLOBALS,
        shader::FULLSCREEN,
        shader::COLOR,
        if motion == Motion::Camera {
            NO_VELOCITY
        } else {
            VELOCITY
        },
        if motion == Motion::Surfaces {
            SURFACES
        } else {
            NO_SURFACES
        },
        SOURCE,
        if alpha { ALPHA } else { "" },
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaaSettings {
    pub history_frames: f32,
    pub moving_history_frames: f32,
    pub variance_gamma: f32,
}

impl Default for TaaSettings {
    fn default() -> Self {
        Self {
            history_frames: 10.0,
            moving_history_frames: 6.0,
            variance_gamma: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaaInputs {
    pub color: TargetId,
    pub depth: TargetId,
    pub velocity: Option<Velocity>,
    pub alpha: bool,
}

#[derive(Debug)]
pub struct TaaOutput<W> {
    pub pass: PassHandle<Taa<W>>,
    pub color: TargetId,
    pub alpha: Option<TargetId>,
}

impl<W> Clone for TaaOutput<W> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<W> Copy for TaaOutput<W> {}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    output_size: [f32; 2],
    render_size: [f32; 2],
    history_cap: f32,
    moving_cap: f32,
    variance_gamma: f32,
    reset: f32,
}

#[derive(Debug)]
pub struct Taa<W> {
    settings: Getter<W, TaaSettings>,
    inputs: TaaInputs,
    history: History,
    alpha_history: Option<History>,
    layout: wgpu::BindGroupLayout,
    pipeline: RenderPipeline,
    params: TrackedBuffer,
    groups: Option<ByParity<wgpu::BindGroup>>,
    sizes: ([f32; 2], [f32; 2]),
    reset: bool,
}

impl<W: 'static> Taa<W> {
    pub fn add(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        inputs: TaaInputs,
        settings: Getter<W, TaaSettings>,
    ) -> TaaOutput<W> {
        let history = graph.history(TargetDesc::new(
            "taa.history",
            HISTORY_FORMAT,
            TargetSize::Output(1.0),
        ));
        let alpha_history = inputs.alpha.then(|| {
            graph.history(TargetDesc::new(
                "taa.alpha",
                ALPHA_HISTORY_FORMAT,
                TargetSize::Output(1.0),
            ))
        });
        let mut entries = vec![
            common::texture_entry(0, FRAGMENT),
            common::depth_entry(1, FRAGMENT),
            common::texture_entry(2, FRAGMENT),
            common::uniform_entry(3, FRAGMENT),
        ];
        if inputs.velocity.is_some() {
            entries.push(common::texture_entry(4, FRAGMENT));
        }
        if inputs.alpha {
            entries.push(common::texture_entry(5, FRAGMENT));
        }
        let layout = common::layout(gpu, "taa", &entries);
        let pipeline_layout = shader::pipeline_layout(gpu, "taa", &[&layout]);
        let module = common::module(
            gpu,
            "taa",
            &shader_parts(Motion::of(inputs.velocity), inputs.alpha),
        );
        let (entry, formats): (&str, &[wgpu::TextureFormat]) = if inputs.alpha {
            ("resolve_alpha", &[HISTORY_FORMAT, ALPHA_HISTORY_FORMAT])
        } else {
            ("resolve", &[HISTORY_FORMAT])
        };
        let pipeline = common::fullscreen(gpu, "taa", &pipeline_layout, &module, entry, formats);
        let pass = graph.add_pass(Self {
            settings,
            inputs,
            history,
            alpha_history,
            layout,
            pipeline,
            params: common::uniform::<Params>(gpu, "taa.params"),
            groups: None,
            sizes: ([1.0; 2], [1.0; 2]),
            reset: true,
        });
        TaaOutput {
            pass,
            color: history.current,
            alpha: alpha_history.map(|alpha| alpha.current),
        }
    }

    pub fn reset(&mut self) {
        self.reset = true;
    }
}

impl<W: 'static> Pass<W> for Taa<W> {
    fn name(&self) -> &'static str {
        "taa"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.history.current, ColorLoad::Clear(wgpu::Color::BLACK));
        if let Some(alpha) = self.alpha_history {
            io.color(alpha.current, ColorLoad::Clear(wgpu::Color::BLACK))
                .sample(alpha.previous);
        }
        io.sample(self.inputs.color)
            .sample(self.inputs.depth)
            .sample(self.history.previous);
        if let Some(velocity) = self.inputs.velocity {
            io.sample(velocity.target);
        }
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let groups = cx.by_parity(|targets| {
            let mut resources = vec![
                (0, Bind::View(targets.view(self.inputs.color))),
                (1, Bind::View(targets.view(self.inputs.depth))),
                (2, Bind::View(targets.view(self.history.previous))),
                (3, Bind::Buffer(&self.params)),
            ];
            if let Some(velocity) = self.inputs.velocity {
                resources.push((4, Bind::View(targets.view(velocity.target))));
            }
            if let Some(alpha) = self.alpha_history {
                resources.push((5, Bind::View(targets.view(alpha.previous))));
            }
            Ok(common::group_at(cx.gpu, "taa", &self.layout, &resources))
        })?;
        self.groups = Some(groups);
        let targets = cx.targets;
        self.sizes = (
            common::extent_of(targets, self.history.current),
            common::extent_of(targets, self.inputs.color),
        );
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let settings = (self.settings)(world);
        let reset = self.reset || !cx.targets.history_valid(self.history.previous);
        self.reset = false;
        let params = Params {
            output_size: self.sizes.0,
            render_size: self.sizes.1,
            history_cap: settings.history_frames.max(1.0),
            moving_cap: settings.moving_history_frames.max(1.0),
            variance_gamma: settings.variance_gamma,
            reset: if reset { 1.0 } else { 0.0 },
        };
        common::write(cx.gpu, &self.params, &params);
        let Some(groups) = &self.groups else {
            return Err(cx.fail("executed before resize built its bind groups"));
        };
        let group = groups.get(cx.targets);
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.fullscreen();
        Ok(())
    }
}
