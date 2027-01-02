use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_core::{Gpu, ZenithError, wgpu};

use crate::{Headless, HeadlessError, Offscreen};

type Mapped = Receiver<Result<(), wgpu::BufferAsyncError>>;

#[derive(Debug)]
struct Slot {
    target: Offscreen,
    pending: Option<(Option<wgpu::SubmissionIndex>, Mapped)>,
}

#[derive(Debug)]
pub struct Reel {
    slots: Vec<Slot>,
    next: usize,
    row: Vec<u8>,
}

impl Reel {
    pub fn size(&self) -> UVec2 {
        self.slots[self.next].target.size
    }

    pub fn in_flight(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.pending.is_some())
            .count()
    }

    fn hand_over<E: From<HeadlessError>>(
        &mut self,
        gpu: &Gpu,
        index: usize,
        emit: &mut impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let slot = &mut self.slots[index];
        let Some((submission, mapped)) = slot.pending.take() else {
            return Ok(());
        };
        gpu.device
            .poll(wgpu::PollType::Wait {
                submission_index: submission,
                timeout: None,
            })
            .map_err(HeadlessError::from)?;
        gpu.check()
            .map_err(|fault| HeadlessError::from(ZenithError::from(fault)))?;
        mapped
            .recv()
            .map_err(|_| HeadlessError::Readback)?
            .map_err(|_| HeadlessError::Readback)?;
        let row = (slot.target.size.x * 4) as usize;
        let padded = slot.target.padded_row as usize;
        let told = {
            let bytes = slot
                .target
                .readback
                .get_mapped_range(..)
                .map_err(|_| HeadlessError::Readback)?;
            if row == padded {
                emit(&bytes)
            } else {
                self.row.clear();
                for line in bytes.chunks(padded) {
                    self.row.extend_from_slice(&line[..row]);
                }
                emit(&self.row)
            }
        };
        slot.target.readback.unmap();
        told
    }
}

impl Headless {
    pub fn reel(&self, size: UVec2, in_flight: usize) -> Reel {
        let slots = (0..in_flight.max(1))
            .map(|_| Slot {
                target: self.offscreen(size),
                pending: None,
            })
            .collect();
        Reel {
            slots,
            next: 0,
            row: Vec::new(),
        }
    }

    pub fn record<S: Scene + ?Sized, E: From<HeadlessError>>(
        &mut self,
        scene: &mut S,
        reel: &mut Reel,
        dt: f32,
        render_scale: f32,
        mut emit: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let index = reel.next;
        reel.hand_over(&self.gpu, index, &mut emit)?;
        let target = &reel.slots[index].target;
        let started = Instant::now();
        self.submit(scene, target, dt, render_scale)?;
        let submission = self.copy(target);
        let (sender, mapped) = channel();
        target
            .readback
            .map_async(wgpu::MapMode::Read, .., move |result| {
                let _ignored = sender.send(result);
            });
        let cpu_ms = started.elapsed().as_secs_f64() * 1000.0;
        self.stats.record_frame(dt * 1000.0, cpu_ms as f32);
        reel.slots[index].pending = Some((submission, mapped));
        reel.next = (index + 1) % reel.slots.len();
        Ok(())
    }

    pub fn finish<E: From<HeadlessError>>(
        &mut self,
        reel: &mut Reel,
        mut emit: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        for _ in 0..reel.slots.len() {
            let index = reel.next;
            reel.hand_over(&self.gpu, index, &mut emit)?;
            reel.next = (index + 1) % reel.slots.len();
        }
        Ok(())
    }
}
