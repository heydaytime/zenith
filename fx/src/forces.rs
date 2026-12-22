use zenith_core::glam::Vec3;

use crate::FxError;

pub const MAX_FORCES: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ForceRecord {
    pub header: [u32; 4],
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub c: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Force {
    CurlNoise {
        frequency: f32,
        strength: f32,
        octaves: u32,
        drift: Vec3,
    },
    Point {
        position: Vec3,
        strength: f32,
        softening: f32,
        range: f32,
    },
    Line {
        origin: Vec3,
        direction: Vec3,
        strength: f32,
        softening: f32,
        range: f32,
    },
    Vortex {
        center: Vec3,
        axis: Vec3,
        strength: f32,
        core: f32,
    },
    Drag {
        coefficient: f32,
    },
    Shape {
        stiffness: f32,
        damping: f32,
    },
    Shock {
        center: Vec3,
        radius: f32,
        thickness: f32,
        strength: f32,
        heat: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Impulse {
    pub center: Vec3,
    pub speed: f32,
    pub heat: f32,
    pub range: f32,
    pub swirl: f32,
}

pub(crate) const KIND_CURL: u32 = 1;
pub(crate) const KIND_POINT: u32 = 2;
pub(crate) const KIND_LINE: u32 = 3;
pub(crate) const KIND_VORTEX: u32 = 4;
pub(crate) const KIND_DRAG: u32 = 5;
pub(crate) const KIND_SHAPE: u32 = 6;
pub(crate) const KIND_IMPULSE: u32 = 7;
pub(crate) const KIND_SHOCK: u32 = 8;

fn record(kind: u32, extra: u32, a: [f32; 4], b: [f32; 4]) -> ForceRecord {
    ForceRecord {
        header: [kind, extra, 0, 0],
        a,
        b,
        c: [0.0; 4],
    }
}

fn window(range: f32) -> f32 {
    if range > 0.0 {
        range.recip().powi(2)
    } else {
        0.0
    }
}

impl Force {
    pub fn record(&self) -> ForceRecord {
        match *self {
            Self::CurlNoise {
                frequency,
                strength,
                octaves,
                drift,
            } => record(
                KIND_CURL,
                octaves.max(1),
                [frequency, strength, 0.0, 0.0],
                drift.extend(0.0).to_array(),
            ),
            Self::Point {
                position,
                strength,
                softening,
                range,
            } => record(
                KIND_POINT,
                0,
                position.extend(strength).to_array(),
                [softening * softening, window(range), 0.0, 0.0],
            ),
            Self::Line {
                origin,
                direction,
                strength,
                softening,
                range,
            } => record(
                KIND_LINE,
                0,
                origin.extend(strength).to_array(),
                direction
                    .normalize_or(Vec3::Y)
                    .extend(softening * softening)
                    .to_array(),
            )
            .with_c([window(range), 0.0, 0.0, 0.0]),
            Self::Vortex {
                center,
                axis,
                strength,
                core,
            } => record(
                KIND_VORTEX,
                0,
                center.extend(strength).to_array(),
                axis.normalize_or(Vec3::Y).extend(core * core).to_array(),
            ),
            Self::Drag { coefficient } => {
                record(KIND_DRAG, 0, [coefficient, 0.0, 0.0, 0.0], [0.0; 4])
            }
            Self::Shape { stiffness, damping } => record(
                KIND_SHAPE,
                0,
                [stiffness * stiffness, 2.0 * damping * stiffness, 0.0, 0.0],
                [0.0; 4],
            ),
            Self::Shock {
                center,
                radius,
                thickness,
                strength,
                heat,
            } => record(
                KIND_SHOCK,
                0,
                center.extend(radius).to_array(),
                [thickness.max(1.0e-3).recip(), strength, heat, 0.0],
            ),
        }
    }
}

impl ForceRecord {
    fn with_c(self, c: [f32; 4]) -> Self {
        Self { c, ..self }
    }
}

impl Impulse {
    pub fn record(&self) -> ForceRecord {
        record(
            KIND_IMPULSE,
            0,
            self.center.extend(self.speed).to_array(),
            [self.heat, window(self.range), self.swirl, 0.0],
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ForceSet {
    records: [ForceRecord; MAX_FORCES],
    len: usize,
}

impl Default for ForceSet {
    fn default() -> Self {
        Self {
            records: [ForceRecord::default(); MAX_FORCES],
            len: 0,
        }
    }
}

impl ForceSet {
    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn push(&mut self, force: Force) -> Result<(), FxError> {
        let slot = self
            .records
            .get_mut(self.len)
            .ok_or(FxError::TooManyForces { max: MAX_FORCES })?;
        *slot = force.record();
        self.len += 1;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn records(&self) -> &[ForceRecord; MAX_FORCES] {
        &self.records
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_rejects_the_seventeenth_force() {
        let mut set = ForceSet::default();
        for _ in 0..MAX_FORCES {
            set.push(Force::Drag { coefficient: 0.1 }).unwrap();
        }
        assert_eq!(
            set.push(Force::Drag { coefficient: 0.1 }),
            Err(FxError::TooManyForces { max: MAX_FORCES })
        );
        set.clear();
        assert!(set.is_empty());
    }

    #[test]
    fn line_direction_is_normalized_and_range_becomes_inverse_square() {
        let line = Force::Line {
            origin: Vec3::ZERO,
            direction: Vec3::new(0.0, 0.0, -4.0),
            strength: 3.0,
            softening: 0.5,
            range: 2.0,
        }
        .record();
        assert_eq!(line.header[0], KIND_LINE);
        assert_eq!(line.b, [0.0, 0.0, -1.0, 0.25]);
        assert_eq!(line.c[0], 0.25);
    }

    #[test]
    fn shock_stores_inverse_thickness() {
        let shock = Force::Shock {
            center: Vec3::Y,
            radius: 2.0,
            thickness: 0.25,
            strength: 3.0,
            heat: 0.5,
        }
        .record();
        assert_eq!(shock.header[0], KIND_SHOCK);
        assert_eq!(shock.a, [0.0, 1.0, 0.0, 2.0]);
        assert_eq!(shock.b, [4.0, 3.0, 0.5, 0.0]);
    }

    #[test]
    fn shape_spring_is_critically_parameterized() {
        let shape = Force::Shape {
            stiffness: 3.0,
            damping: 1.0,
        }
        .record();
        assert_eq!(shape.a[..2], [9.0, 6.0]);
    }
}
