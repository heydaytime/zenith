#![expect(
    clippy::disallowed_methods,
    reason = "every other pipeline is created here"
)]

use std::cell::OnceCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use super::{ComputePipeline, Pipeline, RenderPipeline};
use crate::Gpu;

impl Gpu {
    pub fn render_pipeline(&self, desc: &wgpu::RenderPipelineDescriptor<'_>) -> RenderPipeline {
        Pipeline::new(
            desc.label,
            OnceCell::from(self.device.create_render_pipeline(desc)),
        )
    }

    pub fn render_pipelines<T: Sync>(
        &self,
        wanted: &[T],
        describe: impl Fn(&T, &mut dyn FnMut(&wgpu::RenderPipelineDescriptor<'_>)) + Sync,
    ) -> Vec<RenderPipeline> {
        let device = &self.device;
        let next = AtomicUsize::new(0);
        let made = Mutex::new(Vec::with_capacity(wanted.len()));
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        std::thread::scope(|scope| {
            for _ in 0..threads.min(wanted.len()) {
                scope.spawn(|| {
                    while let Some((index, item)) = {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        wanted.get(index).map(|item| (index, item))
                    } {
                        describe(item, &mut |desc| {
                            let label = desc.label.map(str::to_owned);
                            let pipeline = device.create_render_pipeline(desc);
                            made.lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .push((index, label, pipeline));
                        });
                    }
                });
            }
        });
        let mut made = made.into_inner().unwrap_or_else(PoisonError::into_inner);
        made.sort_unstable_by_key(|(index, ..)| *index);
        made.into_iter()
            .map(|(_, label, pipeline)| Pipeline::new(label.as_deref(), OnceCell::from(pipeline)))
            .collect()
    }

    pub fn compute_pipeline(&self, desc: &wgpu::ComputePipelineDescriptor<'_>) -> ComputePipeline {
        Pipeline::new(
            desc.label,
            OnceCell::from(self.device.create_compute_pipeline(desc)),
        )
    }
}
