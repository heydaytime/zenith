#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring<const N: usize> {
    values: [f32; N],
    len: usize,
    head: usize,
}

impl<const N: usize> Default for Ring<N> {
    fn default() -> Self {
        Self {
            values: [0.0; N],
            len: 0,
            head: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Percentiles {
    pub p50: f32,
    pub p95: f32,
    pub p99: f32,
}

impl<const N: usize> Ring<N> {
    pub fn push(&mut self, value: f32) {
        self.values[self.head] = value;
        self.head = (self.head + 1) % N;
        self.len = (self.len + 1).min(N);
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn values(&self) -> &[f32] {
        &self.values[..self.len]
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn latest(&self) -> Option<f32> {
        (self.len > 0).then(|| self.values[(self.head + N - 1) % N])
    }

    pub fn mean(&self) -> f32 {
        if self.len == 0 {
            return 0.0;
        }
        self.values().iter().sum::<f32>() / self.len as f32
    }

    pub fn percentiles(&self) -> Percentiles {
        Percentiles {
            p50: self.percentile(0.50).unwrap_or_default(),
            p95: self.percentile(0.95).unwrap_or_default(),
            p99: self.percentile(0.99).unwrap_or_default(),
        }
    }

    pub fn percentile(&self, share: f32) -> Option<f32> {
        if self.len == 0 {
            return None;
        }
        let mut sorted = self.values;
        let filled = &mut sorted[..self.len];
        filled.sort_unstable_by(f32::total_cmp);
        let rank = (share.clamp(0.0, 1.0) * (self.len - 1) as f32).round() as usize;
        Some(filled[rank.min(self.len - 1)])
    }

    pub fn clear(&mut self) {
        self.len = 0;
        self.head = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_rank_the_window() {
        let mut ring = Ring::<100>::default();
        for value in 1..=200 {
            ring.push(value as f32);
        }
        assert_eq!(ring.len(), 100);
        let p = ring.percentiles();
        assert!((p.p50 - 151.0).abs() < 1.0);
        assert!((p.p95 - 195.0).abs() < 1.0);
        assert!((p.p99 - 199.0).abs() < 1.0);
        assert_eq!(ring.latest(), Some(200.0));
        assert!((ring.mean() - 150.5).abs() < 1e-3);
    }
}
