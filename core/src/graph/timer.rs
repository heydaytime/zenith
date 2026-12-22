use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use super::error::GraphError;
use crate::Gpu;
use crate::frame::{FrameStats, MAX_TIMED_PASSES};
use crate::gpu::OptionalFeature;
use crate::texture::memory::{MemoryCategory, TrackedBuffer};

const RING: usize = 3;
const SLOT_QUERIES: u32 = MAX_TIMED_PASSES as u32 * 2;
const SLOT_BYTES: u64 = SLOT_QUERIES as u64 * wgpu::QUERY_SIZE as u64;
const QUERY_COUNT: u32 = SLOT_QUERIES * RING as u32;

const IDLE: u8 = 0;
const RECORDING: u8 = 1;
const SUBMITTED: u8 = 2;
const COMPLETE: u8 = 3;
const RESOLVED: u8 = 4;
const MAPPING: u8 = 5;
const MAPPED: u8 = 6;
const FAILED: u8 = 7;

#[derive(Clone, Copy, Debug)]
pub struct TimingSlot<'a> {
    pub(crate) set: &'a wgpu::QuerySet,
    pub(crate) begin: u32,
    pub(crate) end: u32,
}

impl<'a> TimingSlot<'a> {
    pub(crate) fn render(self, first: bool) -> wgpu::RenderPassTimestampWrites<'a> {
        wgpu::RenderPassTimestampWrites {
            query_set: self.set,
            beginning_of_pass_write_index: first.then_some(self.begin),
            end_of_pass_write_index: Some(self.end),
        }
    }

    pub(crate) fn compute(self, first: bool) -> wgpu::ComputePassTimestampWrites<'a> {
        wgpu::ComputePassTimestampWrites {
            query_set: self.set,
            beginning_of_pass_write_index: first.then_some(self.begin),
            end_of_pass_write_index: Some(self.end),
        }
    }
}

#[derive(Debug)]
struct Readback {
    buffer: TrackedBuffer,
    state: Arc<AtomicU8>,
    passes: u32,
    written: u32,
    generation: u64,
}

impl Readback {
    fn base(index: usize) -> u32 {
        index as u32 * SLOT_QUERIES
    }

    fn bytes(&self) -> u64 {
        u64::from(self.passes) * 2 * u64::from(wgpu::QUERY_SIZE)
    }
}

#[derive(Debug)]
struct Queries {
    set: wgpu::QuerySet,
    resolve: TrackedBuffer,
    readbacks: [Readback; RING],
    period_ms: f64,
    recording: Option<usize>,
    scratch: [f32; MAX_TIMED_PASSES],
}

#[derive(Debug)]
pub(crate) struct GpuTimer {
    queries: Option<Queries>,
    passes: u32,
    generation: u64,
}

impl GpuTimer {
    pub(crate) fn new(gpu: &Gpu) -> Self {
        let queries = gpu.has(OptionalFeature::TimestampQuery).then(|| Queries {
            set: gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("zenith.timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: QUERY_COUNT,
            }),
            resolve: gpu.buffer(
                "zenith.timestamps.resolve",
                SLOT_BYTES * RING as u64,
                wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                MemoryCategory::Readback,
            ),
            readbacks: std::array::from_fn(|_| Readback {
                buffer: gpu.buffer(
                    "zenith.timestamps.readback",
                    SLOT_BYTES,
                    wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    MemoryCategory::Readback,
                ),
                state: Arc::new(AtomicU8::new(IDLE)),
                passes: 0,
                written: 0,
                generation: 0,
            }),
            period_ms: f64::from(gpu.queue.get_timestamp_period()) / 1.0e6,
            recording: None,
            scratch: [0.0; MAX_TIMED_PASSES],
        });
        Self {
            queries,
            passes: 0,
            generation: 0,
        }
    }

    pub(crate) fn reset(&mut self, passes: usize) {
        self.passes = passes as u32;
        self.generation += 1;
    }

    pub(crate) fn begin_frame(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let passes = self.passes;
        let generation = self.generation;
        let Some(queries) = self.queries.as_mut() else {
            return;
        };
        for (index, readback) in queries.readbacks.iter_mut().enumerate() {
            if readback.state.load(Ordering::Acquire) != COMPLETE {
                continue;
            }
            let base = Readback::base(index);
            let offset = u64::from(base) * u64::from(wgpu::QUERY_SIZE);
            encoder.resolve_query_set(
                &queries.set,
                base..base + readback.passes * 2,
                &queries.resolve,
                offset,
            );
            encoder.copy_buffer_to_buffer(
                &queries.resolve,
                offset,
                &readback.buffer,
                0,
                Some(readback.bytes()),
            );
            readback.state.store(RESOLVED, Ordering::Release);
        }
        queries.recording = None;
        if passes == 0 {
            return;
        }
        let free = queries
            .readbacks
            .iter()
            .position(|readback| readback.state.load(Ordering::Acquire) == IDLE);
        if let Some(index) = free {
            let readback = &mut queries.readbacks[index];
            readback.state.store(RECORDING, Ordering::Release);
            readback.passes = passes;
            readback.written = 0;
            readback.generation = generation;
            queries.recording = Some(index);
        }
    }

    pub(crate) fn slot(&self, pass: usize) -> Option<TimingSlot<'_>> {
        let queries = self.queries.as_ref()?;
        let begin = Readback::base(queries.recording?) + pass as u32 * 2;
        Some(TimingSlot {
            set: &queries.set,
            begin,
            end: begin + 1,
        })
    }

    pub(crate) fn mark_written(&mut self, pass: usize) {
        if let Some(queries) = self.queries.as_mut()
            && let Some(index) = queries.recording
        {
            queries.readbacks[index].written |= 1 << pass;
        }
    }

    pub(crate) fn after_submit(&mut self, queue: &wgpu::Queue) {
        let Some(queries) = self.queries.as_mut() else {
            return;
        };
        for readback in &queries.readbacks {
            if readback.state.load(Ordering::Acquire) != RESOLVED {
                continue;
            }
            readback.state.store(MAPPING, Ordering::Release);
            let state = Arc::clone(&readback.state);
            readback
                .buffer
                .map_async(wgpu::MapMode::Read, 0..readback.bytes(), move |result| {
                    state.store(
                        if result.is_ok() { MAPPED } else { FAILED },
                        Ordering::Release,
                    );
                });
        }
        if let Some(index) = queries.recording.take() {
            let state = Arc::clone(&queries.readbacks[index].state);
            state.store(SUBMITTED, Ordering::Release);
            queue.on_submitted_work_done(move || state.store(COMPLETE, Ordering::Release));
        }
    }

    pub(crate) fn collect(&mut self, stats: &mut FrameStats) -> Result<(), GraphError> {
        let generation = self.generation;
        let Some(queries) = self.queries.as_mut() else {
            return Ok(());
        };
        for readback in &mut queries.readbacks {
            match readback.state.load(Ordering::Acquire) {
                MAPPED => {}
                FAILED => return Err(GraphError::TimerReadback),
                _ => continue,
            }
            let passes = readback.passes as usize;
            {
                let view = readback
                    .buffer
                    .get_mapped_range(0..readback.bytes())
                    .map_err(|_| GraphError::TimerReadback)?;
                exclusive_ticks(
                    view.as_chunks::<16>().0,
                    readback.written,
                    queries.period_ms,
                    &mut queries.scratch[..passes],
                );
            }
            readback.buffer.unmap();
            readback.state.store(IDLE, Ordering::Release);
            if readback.generation == generation {
                stats.record_gpu(queries.scratch[..passes].iter().copied());
            }
        }
        Ok(())
    }
}

fn exclusive_ticks(pairs: &[[u8; 16]], written: u32, period_ms: f64, out: &mut [f32]) {
    let mut previous_end: Option<u64> = None;
    for (index, (slot, pair)) in out.iter_mut().zip(pairs).enumerate() {
        *slot = 0.0;
        if written & (1 << index) == 0 {
            continue;
        }
        let begin: u64 = bytemuck::pod_read_unaligned(&pair[..8]);
        let end: u64 = bytemuck::pod_read_unaligned(&pair[8..]);
        let start = previous_end.map_or(begin, |previous| previous.max(begin));
        *slot = (end.saturating_sub(start) as f64 * period_ms) as f32;
        previous_end = Some(previous_end.map_or(end, |previous| previous.max(end)));
    }
}

#[cfg(test)]
mod tests {
    use super::exclusive_ticks;

    fn pair(begin: u64, end: u64) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&begin.to_le_bytes());
        bytes[8..].copy_from_slice(&end.to_le_bytes());
        bytes
    }

    #[test]
    fn overlapping_passes_are_charged_from_the_previous_end() {
        let pairs = [pair(100, 1100), pair(110, 1150), pair(900, 1180)];
        let mut out = [0.0; 3];
        exclusive_ticks(&pairs, 0b111, 0.5, &mut out);
        assert_eq!(out, [500.0, 25.0, 15.0]);
    }

    #[test]
    fn unwritten_passes_report_zero_and_do_not_move_the_clock() {
        let pairs = [pair(100, 600), pair(7, 9), pair(700, 900)];
        let mut out = [0.0; 3];
        exclusive_ticks(&pairs, 0b101, 0.5, &mut out);
        assert_eq!(out, [250.0, 0.0, 100.0]);
    }

    #[test]
    fn an_idle_gap_before_a_pass_is_not_charged_to_it() {
        let pairs = [pair(0, 100), pair(400, 500)];
        let mut out = [0.0; 2];
        exclusive_ticks(&pairs, 0b11, 0.5, &mut out);
        assert_eq!(out, [50.0, 50.0]);
    }
}
