#![expect(
    clippy::disallowed_methods,
    reason = "every other pipeline is created here"
)]

use std::cell::OnceCell;

use super::{ComputePipeline, Pipeline, RenderPipeline};
use crate::Gpu;

impl Gpu {
    pub fn render_pipeline(&self, desc: &wgpu::RenderPipelineDescriptor<'_>) -> RenderPipeline {
        Pipeline::new(
            desc.label,
            OnceCell::from(self.device.create_render_pipeline(desc)),
        )
    }

    pub fn compute_pipeline(&self, desc: &wgpu::ComputePipelineDescriptor<'_>) -> ComputePipeline {
        Pipeline::new(
            desc.label,
            OnceCell::from(self.device.create_compute_pipeline(desc)),
        )
    }
}
