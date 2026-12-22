use super::image::{
    DecodeId, Decoded, ImageLimits, ImageSize, ImageSource, ImageStats, LayerState,
};
use super::{AssetBackend, AssetError, AssetId, TextureOptions};

#[derive(Debug)]
pub(super) enum Target {
    Texture {
        entry: AssetId,
        options: TextureOptions,
    },
    Layer {
        texture: wgpu::Texture,
        layer: u32,
        origin: [u32; 2],
    },
}

#[derive(Debug)]
enum Phase {
    Free,
    Queued(ImageSource),
    Decoding,
    Decoded(ImageSize),
    Ready,
    Failed(AssetError),
    Cancelled,
}

#[derive(Debug)]
struct Job {
    generation: u32,
    priority: i32,
    sequence: u64,
    label: String,
    phase: Phase,
    target: Option<Target>,
}

#[derive(Debug)]
pub(super) struct Landing {
    pub(super) id: DecodeId,
    pub(super) label: String,
    pub(super) size: ImageSize,
    pub(super) target: Target,
}

#[derive(Debug, Default)]
pub(super) struct Images {
    jobs: Vec<Job>,
    free: Vec<u32>,
    limits: ImageLimits,
    queued: u32,
    decoding: u32,
    decoded: u32,
    sequence: u64,
    uploaded: u64,
    failed: u64,
    cancelled: u64,
    pub(super) arrivals: Vec<Decoded>,
}

impl Images {
    pub(super) fn limits(&self) -> ImageLimits {
        self.limits
    }

    pub(super) fn stats(&self) -> ImageStats {
        ImageStats {
            queued: self.queued,
            decoding: self.decoding,
            decoded: self.decoded,
            uploaded: self.uploaded,
            failed: self.failed,
            cancelled: self.cancelled,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.queued + self.decoding + self.decoded > 0
    }

    pub(super) fn submit(
        &mut self,
        source: ImageSource,
        target: Target,
        priority: i32,
    ) -> DecodeId {
        let label = source.label().to_owned();
        self.sequence += 1;
        self.queued += 1;
        let job = Job {
            generation: 0,
            priority,
            sequence: self.sequence,
            label,
            phase: Phase::Queued(source),
            target: Some(target),
        };
        if let Some(slot) = self.free.pop() {
            let entry = &mut self.jobs[slot as usize];
            let generation = entry.generation;
            *entry = Job { generation, ..job };
            DecodeId { slot, generation }
        } else {
            self.jobs.push(job);
            DecodeId {
                slot: (self.jobs.len() - 1) as u32,
                generation: 0,
            }
        }
    }

    pub(super) fn fail_now(&mut self, id: DecodeId, error: AssetError) {
        if let Some(job) = self.job_mut(id)
            && matches!(job.phase, Phase::Queued(_))
        {
            job.phase = Phase::Failed(error);
            self.queued -= 1;
            self.failed += 1;
        }
    }

    fn job(&self, id: DecodeId) -> Option<&Job> {
        self.jobs
            .get(id.slot as usize)
            .filter(|job| job.generation == id.generation && !matches!(job.phase, Phase::Free))
    }

    fn job_mut(&mut self, id: DecodeId) -> Option<&mut Job> {
        self.jobs
            .get_mut(id.slot as usize)
            .filter(|job| job.generation == id.generation && !matches!(job.phase, Phase::Free))
    }

    pub(super) fn state(&self, id: DecodeId) -> Option<LayerState> {
        self.job(id).map(|job| match job.phase {
            Phase::Queued(_) => LayerState::Queued,
            Phase::Decoding => LayerState::Decoding,
            Phase::Decoded(_) => LayerState::Decoded,
            Phase::Ready => LayerState::Ready,
            Phase::Failed(_) => LayerState::Failed,
            Phase::Free | Phase::Cancelled => LayerState::Cancelled,
        })
    }

    pub(super) fn error(&self, id: DecodeId) -> Option<&AssetError> {
        match &self.job(id)?.phase {
            Phase::Failed(error) => Some(error),
            _ => None,
        }
    }

    pub(super) fn set_priority(&mut self, id: DecodeId, priority: i32) {
        if let Some(job) = self.job_mut(id) {
            job.priority = priority;
        }
    }

    pub(super) fn cancel(&mut self, id: DecodeId) -> bool {
        let Some(job) = self.job_mut(id) else {
            return false;
        };
        if !matches!(job.phase, Phase::Queued(_)) {
            return false;
        }
        job.phase = Phase::Cancelled;
        job.target = None;
        self.queued -= 1;
        self.cancelled += 1;
        true
    }

    pub(super) fn release(&mut self, id: DecodeId, backend: &mut dyn AssetBackend) {
        let Some(job) = self.job_mut(id) else {
            return;
        };
        let phase = std::mem::replace(&mut job.phase, Phase::Free);
        job.target = None;
        job.generation = job.generation.wrapping_add(1);
        match phase {
            Phase::Queued(_) => {
                self.queued -= 1;
                self.cancelled += 1;
            }
            Phase::Decoding => {
                self.decoding -= 1;
                self.cancelled += 1;
                backend.discard_decoded(id);
            }
            Phase::Decoded(_) => {
                self.decoded -= 1;
                self.cancelled += 1;
                backend.discard_decoded(id);
            }
            Phase::Free | Phase::Ready | Phase::Failed(_) | Phase::Cancelled => {}
        }
        self.free.push(id.slot);
    }

    pub(super) fn sequence(&self) -> u64 {
        self.sequence
    }

    pub(super) fn release_through(&mut self, sequence: u64, backend: &mut dyn AssetBackend) {
        for slot in 0..self.jobs.len() as u32 {
            let job = &self.jobs[slot as usize];
            if matches!(job.phase, Phase::Free) || job.sequence > sequence {
                continue;
            }
            let generation = job.generation;
            self.release(DecodeId { slot, generation }, backend);
        }
    }

    fn retire(&mut self, slot: u32) {
        let job = &mut self.jobs[slot as usize];
        job.phase = Phase::Free;
        job.target = None;
        job.generation = job.generation.wrapping_add(1);
        self.free.push(slot);
    }

    fn best(&self, wanted: impl Fn(&Phase) -> bool) -> Option<u32> {
        let mut best: Option<(u32, i32, u64)> = None;
        for (slot, job) in self.jobs.iter().enumerate() {
            if !wanted(&job.phase) {
                continue;
            }
            let better = best.is_none_or(|(_, priority, sequence)| {
                job.priority > priority || (job.priority == priority && job.sequence < sequence)
            });
            if better {
                best = Some((slot as u32, job.priority, job.sequence));
            }
        }
        best.map(|(slot, _, _)| slot)
    }

    pub(super) fn pump(&mut self, backend: &mut dyn AssetBackend) {
        while self.queued > 0 && self.decoding + self.decoded < self.limits.max_decodes {
            let Some(slot) = self.best(|phase| matches!(phase, Phase::Queued(_))) else {
                return;
            };
            let job = &mut self.jobs[slot as usize];
            let Phase::Queued(source) = std::mem::replace(&mut job.phase, Phase::Decoding) else {
                return;
            };
            let id = DecodeId {
                slot,
                generation: job.generation,
            };
            self.queued -= 1;
            self.decoding += 1;
            backend.decode(id, source);
        }
    }

    pub(super) fn land(&mut self, decoded: Decoded) -> Option<(AssetId, AssetError)> {
        let job = self.job_mut(decoded.id)?;
        if !matches!(job.phase, Phase::Decoding) {
            return None;
        }
        let texture_entry = match job.target {
            Some(Target::Texture { entry, .. }) => Some(entry),
            _ => None,
        };
        match decoded.result {
            Ok(size) => {
                job.phase = Phase::Decoded(size);
                self.decoding -= 1;
                self.decoded += 1;
                None
            }
            Err(error) => {
                job.phase = Phase::Failed(error.clone());
                job.target = None;
                self.decoding -= 1;
                self.failed += 1;
                texture_entry.map(|entry| {
                    self.retire(decoded.id.slot);
                    (entry, error)
                })
            }
        }
    }

    pub(super) fn next_landing(&mut self) -> Option<Landing> {
        let slot = self.best(|phase| matches!(phase, Phase::Decoded(_)))?;
        let job = &mut self.jobs[slot as usize];
        let Phase::Decoded(size) = job.phase else {
            return None;
        };
        let target = job.target.take()?;
        job.phase = Phase::Ready;
        self.decoded -= 1;
        Some(Landing {
            id: DecodeId {
                slot,
                generation: job.generation,
            },
            label: std::mem::take(&mut job.label),
            size,
            target,
        })
    }

    pub(super) fn finish(&mut self, landing: &Landing, result: Result<(), AssetError>) {
        let slot = landing.id.slot;
        match (&landing.target, result) {
            (Target::Texture { .. }, Ok(())) => {
                self.uploaded += 1;
                self.retire(slot);
            }
            (Target::Texture { .. }, Err(_)) => {
                self.failed += 1;
                self.retire(slot);
            }
            (Target::Layer { .. }, Ok(())) => self.uploaded += 1,
            (Target::Layer { .. }, Err(error)) => {
                self.failed += 1;
                self.jobs[slot as usize].phase = Phase::Failed(error);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Gpu;
    use crate::assets::image::ImageDest;
    use crate::assets::{Completion, RequestKind};

    #[derive(Debug, Default)]
    struct Recorder {
        started: Vec<String>,
        discarded: Vec<DecodeId>,
    }

    impl AssetBackend for Recorder {
        fn request(&mut self, _id: AssetId, _path: &str, _kind: RequestKind) {}

        fn poll(&mut self, _gpu: &Gpu, _completed: &mut Vec<Completion>) {}

        fn wait(&mut self, _gpu: &Gpu, _completed: &mut Vec<Completion>) -> Result<(), AssetError> {
            Ok(())
        }

        fn decode(&mut self, _id: DecodeId, source: ImageSource) {
            self.started.push(source.label().to_owned());
        }

        fn poll_decoded(&mut self, _decoded: &mut Vec<Decoded>) {}

        fn wait_decoded(&mut self, _decoded: &mut Vec<Decoded>) -> Result<(), AssetError> {
            Ok(())
        }

        fn upload_decoded(
            &mut self,
            _gpu: &Gpu,
            _id: DecodeId,
            _dest: ImageDest<'_>,
        ) -> Result<(), AssetError> {
            Ok(())
        }

        fn discard_decoded(&mut self, id: DecodeId) {
            self.discarded.push(id);
        }
    }

    fn submit(images: &mut Images, name: &str, priority: i32) -> DecodeId {
        images.submit(
            ImageSource::Path(name.to_owned()),
            Target::Texture {
                entry: AssetId {
                    slot: 0,
                    generation: 0,
                },
                options: TextureOptions::DATA,
            },
            priority,
        )
    }

    fn landed(id: DecodeId) -> Decoded {
        Decoded {
            id,
            result: Ok(ImageSize {
                width: 1,
                height: 1,
            }),
        }
    }

    #[test]
    fn decodes_start_by_priority_within_the_cap() {
        let mut images = Images {
            limits: ImageLimits {
                max_decodes: 2,
                max_uploads_per_frame: 1,
            },
            ..Images::default()
        };
        let mut backend = Recorder::default();
        let low = submit(&mut images, "low", 0);
        let high = submit(&mut images, "high", 5);
        let mid_a = submit(&mut images, "mid-a", 3);
        let mid_b = submit(&mut images, "mid-b", 3);
        images.pump(&mut backend);
        assert_eq!(backend.started, ["high", "mid-a"]);
        assert_eq!(images.state(high), Some(LayerState::Decoding));
        assert_eq!(images.state(mid_b), Some(LayerState::Queued));
        assert!(images.cancel(mid_b));
        assert!(!images.cancel(high));
        assert_eq!(images.state(mid_b), Some(LayerState::Cancelled));
        images.set_priority(low, 9);
        assert_eq!(images.land(landed(high)), None);
        images.pump(&mut backend);
        assert_eq!(backend.started, ["high", "mid-a"]);
        let landing = images.next_landing().unwrap();
        assert_eq!(landing.id, high);
        images.finish(&landing, Ok(()));
        images.pump(&mut backend);
        assert_eq!(backend.started, ["high", "mid-a", "low"]);
        images.release(mid_a, &mut backend);
        assert_eq!(backend.discarded, [mid_a]);
        assert_eq!(images.state(mid_a), None);
        assert_eq!(images.state(high), None);
        let reused = submit(&mut images, "reused", 0);
        assert_ne!(reused, mid_a);
        assert_eq!(images.land(landed(mid_a)), None);
        assert_eq!(images.stats().decoding, 1);
        assert_eq!(images.stats().queued, 1);
        assert_eq!(images.stats().uploaded, 1);
        assert_eq!(images.stats().cancelled, 2);
    }
}
