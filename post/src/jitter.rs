use zenith_core::glam::Vec2;

pub const BASE_PHASES: u32 = 8;
pub const MAX_PHASES: u32 = 64;

pub fn halton(mut index: u32, base: u32) -> f32 {
    let mut fraction = 1.0;
    let mut result = 0.0;
    let inverse = 1.0 / base as f32;
    while index > 0 {
        fraction *= inverse;
        result += fraction * (index % base) as f32;
        index /= base;
    }
    result
}

pub fn phase_count(render_scale: f32) -> u32 {
    let scale = render_scale.clamp(0.25, 1.0);
    let phases = (BASE_PHASES as f32 / (scale * scale)).ceil() as u32;
    phases.clamp(BASE_PHASES, MAX_PHASES)
}

pub fn jitter(frame_index: u64, render_scale: f32) -> Vec2 {
    let phases = u64::from(phase_count(render_scale));
    let phase = (frame_index % phases) as u32 + 1;
    Vec2::new(halton(phase, 2) - 0.5, halton(phase, 3) - 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halton_matches_the_radical_inverse() {
        let base2: Vec<f32> = (1..=4).map(|index| halton(index, 2)).collect();
        assert_eq!(base2, vec![0.5, 0.25, 0.75, 0.125]);
        let base3: Vec<f32> = (1..=4).map(|index| halton(index, 3)).collect();
        let expected = [1.0 / 3.0, 2.0 / 3.0, 1.0 / 9.0, 4.0 / 9.0];
        for (got, want) in base3.iter().zip(expected) {
            assert!((got - want).abs() < 1e-6);
        }
    }

    #[test]
    fn jitter_stays_inside_the_pixel_and_averages_to_its_centre() {
        let phases = phase_count(1.0);
        assert_eq!(phases, BASE_PHASES);
        let mut sum = Vec2::ZERO;
        for frame in 0..u64::from(phases) {
            let offset = jitter(frame, 1.0);
            assert!(offset.x.abs() <= 0.5 && offset.y.abs() <= 0.5);
            sum += offset;
        }
        let mean = sum / phases as f32;
        assert!(mean.length() < 0.07, "mean {mean}");
        assert_eq!(jitter(0, 1.0), jitter(u64::from(phases), 1.0));
    }

    #[test]
    fn upscaling_uses_more_phases() {
        assert_eq!(phase_count(0.5), 32);
        assert_eq!(phase_count(0.75), 15);
        assert_eq!(phase_count(0.1), MAX_PHASES);
    }

    #[test]
    fn consecutive_phases_are_distinct() {
        let first = jitter(0, 1.0);
        for frame in 1..u64::from(BASE_PHASES) {
            assert!(jitter(frame, 1.0).distance(first) > 0.05);
        }
    }
}
