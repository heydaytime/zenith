use zenith_core::glam::Vec3;

use crate::FxError;

pub const MAX_STOPS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorRamp {
    stops: [[f32; 4]; MAX_STOPS],
    len: u32,
}

impl ColorRamp {
    pub fn new(stops: &[(f32, Vec3)]) -> Result<Self, FxError> {
        let ascending = stops.windows(2).all(|pair| pair[0].0 <= pair[1].0);
        if stops.is_empty() || stops.len() > MAX_STOPS || !ascending {
            return Err(FxError::Ramp {
                stops: stops.len(),
                max: MAX_STOPS,
            });
        }
        let mut packed = [[0.0; 4]; MAX_STOPS];
        for (slot, (position, color)) in packed.iter_mut().zip(stops) {
            *slot = color.extend(*position).to_array();
        }
        Ok(Self {
            stops: packed,
            len: stops.len() as u32,
        })
    }

    pub fn white() -> Self {
        Self {
            stops: [[1.0; 4]; MAX_STOPS],
            len: 1,
        }
    }

    pub fn sample(&self, coordinate: f32) -> Vec3 {
        let stops = &self.stops[..self.len as usize];
        let color = |stop: &[f32; 4]| Vec3::new(stop[0], stop[1], stop[2]);
        let mut previous = &stops[0];
        if coordinate <= previous[3] {
            return color(previous);
        }
        for next in &stops[1..] {
            if coordinate <= next[3] {
                let span = (next[3] - previous[3]).max(1.0e-6);
                return color(previous).lerp(color(next), (coordinate - previous[3]) / span);
            }
            previous = next;
        }
        color(previous)
    }

    pub(crate) fn packed(&self) -> ([[f32; 4]; MAX_STOPS], u32) {
        (self.stops, self.len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_interpolates_and_clamps() {
        let ramp = ColorRamp::new(&[(0.0, Vec3::ZERO), (1.0, Vec3::new(2.0, 4.0, 6.0))]).unwrap();
        assert!(ramp.sample(-1.0).length() < 1e-6);
        assert!(ramp.sample(0.25).distance(Vec3::new(0.5, 1.0, 1.5)) < 1e-6);
        assert!(ramp.sample(3.0).distance(Vec3::new(2.0, 4.0, 6.0)) < 1e-6);
    }

    #[test]
    fn ramp_rejects_descending_and_oversized_stops() {
        assert!(ColorRamp::new(&[(1.0, Vec3::ONE), (0.0, Vec3::ONE)]).is_err());
        assert!(ColorRamp::new(&[]).is_err());
        assert!(ColorRamp::new(&[(0.0, Vec3::ONE); MAX_STOPS + 1]).is_err());
    }
}
