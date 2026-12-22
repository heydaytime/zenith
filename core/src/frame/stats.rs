use super::ring::Ring;

pub const MAX_TIMED_PASSES: usize = 32;
pub const FRAME_WINDOW: usize = 240;
pub const PASS_WINDOW: usize = 120;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PassTiming {
    pub name: &'static str,
    pub ms: Ring<PASS_WINDOW>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameStats {
    pub interval_ms: Ring<FRAME_WINDOW>,
    pub cpu_ms: Ring<FRAME_WINDOW>,
    pub gpu_ms: Ring<FRAME_WINDOW>,
    pub draws: Ring<FRAME_WINDOW>,
    pub triangles: Ring<FRAME_WINDOW>,
    passes: [PassTiming; MAX_TIMED_PASSES],
    pass_count: usize,
    unread_gpu_ms: f32,
    unread_gpu_frames: u32,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self {
            interval_ms: Ring::default(),
            cpu_ms: Ring::default(),
            gpu_ms: Ring::default(),
            draws: Ring::default(),
            triangles: Ring::default(),
            passes: [PassTiming::default(); MAX_TIMED_PASSES],
            pass_count: 0,
            unread_gpu_ms: 0.0,
            unread_gpu_frames: 0,
        }
    }
}

impl FrameStats {
    pub(crate) fn set_pass_names<'a>(&mut self, names: impl IntoIterator<Item = &'a &'static str>) {
        self.pass_count = 0;
        self.gpu_ms.clear();
        for (slot, name) in self.passes.iter_mut().zip(names) {
            *slot = PassTiming {
                name,
                ms: Ring::default(),
            };
            self.pass_count += 1;
        }
    }

    pub(crate) fn record_gpu(&mut self, pass_ms: impl IntoIterator<Item = f32>) {
        let mut total = 0.0;
        for (slot, ms) in self.passes[..self.pass_count].iter_mut().zip(pass_ms) {
            slot.ms.push(ms);
            total += ms;
        }
        self.gpu_ms.push(total);
        self.unread_gpu_ms += total;
        self.unread_gpu_frames += 1;
    }

    pub fn take_gpu_mean(&mut self) -> Option<f32> {
        let frames = std::mem::take(&mut self.unread_gpu_frames);
        let total = std::mem::take(&mut self.unread_gpu_ms);
        (frames > 0).then(|| total / frames as f32)
    }

    pub fn record_frame(&mut self, interval_ms: f32, cpu_ms: f32) {
        self.interval_ms.push(interval_ms);
        self.cpu_ms.push(cpu_ms);
    }

    pub(crate) fn record_draws(&mut self, draws: u32, triangles: u64) {
        self.draws.push(draws as f32);
        self.triangles.push(triangles as f32);
    }

    pub fn clear_samples(&mut self) {
        self.interval_ms.clear();
        self.cpu_ms.clear();
        self.gpu_ms.clear();
        self.draws.clear();
        self.triangles.clear();
        for pass in &mut self.passes[..self.pass_count] {
            pass.ms.clear();
        }
    }

    pub fn passes(&self) -> &[PassTiming] {
        &self.passes[..self.pass_count]
    }

    pub fn has_gpu_timing(&self) -> bool {
        !self.gpu_ms.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_samples_keeps_pass_names_so_later_timings_still_land() {
        let mut stats = FrameStats::default();
        stats.set_pass_names(&["scene", "post"]);
        stats.record_gpu([1.0, 2.0]);
        stats.record_frame(16.0, 0.5);
        stats.clear_samples();
        assert!(stats.gpu_ms.is_empty() && stats.interval_ms.is_empty());
        assert!(stats.passes().iter().all(|pass| pass.ms.is_empty()));
        stats.record_gpu([3.0, 4.0]);
        assert_eq!(stats.gpu_ms.latest(), Some(7.0));
        assert_eq!(stats.passes()[1].name, "post");
        assert_eq!(stats.passes()[1].ms.latest(), Some(4.0));
    }

    #[test]
    fn the_unread_gpu_mean_covers_every_frame_since_the_last_read() {
        let mut stats = FrameStats::default();
        stats.set_pass_names(&["scene"]);
        assert_eq!(stats.take_gpu_mean(), None);
        stats.record_gpu([2.0]);
        stats.record_gpu([4.0]);
        assert_eq!(stats.take_gpu_mean(), Some(3.0));
        assert_eq!(stats.take_gpu_mean(), None);
    }
}
