use std::ops::{Deref, DerefMut, Range};

use super::error::PassError;
use super::io::PassKind;
use super::targets::Targets;
use super::timer::TimingSlot;
use crate::Gpu;
use crate::frame::FrameTime;
use crate::globals::GLOBALS_GROUP;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawCounters {
    pub draws: u32,
    pub triangles: u64,
}

impl DrawCounters {
    fn record(&mut self, vertices: &Range<u32>, instances: &Range<u32>) {
        self.draws += 1;
        self.triangles += u64::from(vertices.len() as u32 / 3) * instances.len() as u64;
    }
}

#[derive(Debug)]
pub struct Raster<'a> {
    pass: wgpu::RenderPass<'a>,
    counters: &'a mut DrawCounters,
}

impl Raster<'_> {
    pub fn draw(&mut self, vertices: Range<u32>, instances: Range<u32>) {
        self.counters.record(&vertices, &instances);
        self.pass.draw(vertices, instances);
    }

    pub fn draw_indexed(&mut self, indices: Range<u32>, base_vertex: i32, instances: Range<u32>) {
        self.counters.record(&indices, &instances);
        self.pass.draw_indexed(indices, base_vertex, instances);
    }

    pub fn fullscreen(&mut self) {
        self.draw(0..3, 0..1);
    }
}

impl<'a> Deref for Raster<'a> {
    type Target = wgpu::RenderPass<'a>;

    fn deref(&self) -> &wgpu::RenderPass<'a> {
        &self.pass
    }
}

impl<'a> DerefMut for Raster<'a> {
    fn deref_mut(&mut self) -> &mut wgpu::RenderPass<'a> {
        &mut self.pass
    }
}

#[derive(Debug)]
pub struct EncoderRecorder<'a> {
    encoder: &'a mut wgpu::CommandEncoder,
    timing: Option<TimingSlot<'a>>,
    started: bool,
    globals: &'a wgpu::BindGroup,
    counters: &'a mut DrawCounters,
}

impl EncoderRecorder<'_> {
    pub fn raw(&mut self) -> &mut wgpu::CommandEncoder {
        self.encoder
    }

    pub fn render_pass<'p>(
        &'p mut self,
        label: &str,
        color_attachments: &[Option<wgpu::RenderPassColorAttachment<'_>>],
        depth_stencil_attachment: Option<wgpu::RenderPassDepthStencilAttachment<'_>>,
    ) -> Raster<'p> {
        let first = !self.started;
        self.started = true;
        let mut pass = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments,
            depth_stencil_attachment,
            timestamp_writes: self.timing.map(|slot| slot.render(first)),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(GLOBALS_GROUP, self.globals, &[]);
        Raster {
            pass,
            counters: &mut *self.counters,
        }
    }

    pub fn compute_pass(&mut self, label: &str) -> wgpu::ComputePass<'_> {
        let first = !self.started;
        self.started = true;
        let mut pass = self
            .encoder
            .begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(label),
                timestamp_writes: self.timing.map(|slot| slot.compute(first)),
            });
        pass.set_bind_group(GLOBALS_GROUP, self.globals, &[]);
        pass
    }
}

#[derive(Debug)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(
        clippy::large_enum_variant,
        reason = "one recorder lives on the stack per pass; boxing it would allocate every frame"
    )
)]
pub(crate) enum Recorder<'a> {
    Render(Raster<'a>),
    Compute(wgpu::ComputePass<'a>),
    Encoder(EncoderRecorder<'a>),
}

impl Recorder<'_> {
    fn kind(&self) -> PassKind {
        match self {
            Self::Render(_) => PassKind::Raster,
            Self::Compute(_) => PassKind::Compute,
            Self::Encoder(_) => PassKind::Encoder,
        }
    }
}

#[derive(Debug)]
pub struct PassCx<'a> {
    pub gpu: &'a Gpu,
    pub targets: &'a Targets,
    pub output: &'a wgpu::TextureView,
    pub time: FrameTime,
    name: &'static str,
    recorder: Recorder<'a>,
}

impl<'a> PassCx<'a> {
    pub(crate) fn new(
        gpu: &'a Gpu,
        targets: &'a Targets,
        output: &'a wgpu::TextureView,
        time: FrameTime,
        name: &'static str,
        recorder: Recorder<'a>,
    ) -> Self {
        Self {
            gpu,
            targets,
            output,
            time,
            name,
            recorder,
        }
    }

    pub(crate) fn render_recorder(
        pass: wgpu::RenderPass<'a>,
        counters: &'a mut DrawCounters,
    ) -> Recorder<'a> {
        Recorder::Render(Raster { pass, counters })
    }

    pub(crate) fn encoder_recorder(
        encoder: &'a mut wgpu::CommandEncoder,
        timing: Option<TimingSlot<'a>>,
        globals: &'a wgpu::BindGroup,
        counters: &'a mut DrawCounters,
    ) -> Recorder<'a> {
        Recorder::Encoder(EncoderRecorder {
            encoder,
            timing,
            started: false,
            globals,
            counters,
        })
    }

    pub(crate) fn timed(&self) -> bool {
        match &self.recorder {
            Recorder::Render(_) | Recorder::Compute(_) => true,
            Recorder::Encoder(recorder) => recorder.started,
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    fn wrong(&self, expected: PassKind) -> PassError {
        PassError::WrongKind {
            pass: self.name,
            expected,
            actual: self.recorder.kind(),
        }
    }

    pub fn raster(&mut self) -> Result<&mut Raster<'a>, PassError> {
        let error = self.wrong(PassKind::Raster);
        match &mut self.recorder {
            Recorder::Render(raster) => Ok(raster),
            _ => Err(error),
        }
    }

    pub fn compute(&mut self) -> Result<&mut wgpu::ComputePass<'a>, PassError> {
        let error = self.wrong(PassKind::Compute);
        match &mut self.recorder {
            Recorder::Compute(pass) => Ok(pass),
            _ => Err(error),
        }
    }

    pub fn encoder(&mut self) -> Result<&mut EncoderRecorder<'a>, PassError> {
        let error = self.wrong(PassKind::Encoder);
        match &mut self.recorder {
            Recorder::Encoder(recorder) => Ok(recorder),
            _ => Err(error),
        }
    }

    pub fn fail(&self, message: impl Into<String>) -> PassError {
        PassError::Failed {
            pass: self.name,
            message: message.into(),
        }
    }
}
