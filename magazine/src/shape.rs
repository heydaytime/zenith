use zenith_core::glam::{Vec2, Vec3};

pub const MAX_SEGMENTS: usize = 4;
pub const HINGE_STEPS: u32 = 6;
pub const FREE_STEPS: u32 = 40;
pub const Y_STEPS: u32 = 16;
pub const PARAM_STEPS: u32 = MAX_SEGMENTS as u32 * HINGE_STEPS + FREE_STEPS;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Segment {
    pub start: f32,
    pub end: f32,
    pub curvature: f32,
    pub angle: f32,
    pub origin: Vec2,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SheetShape {
    pub segments: [Segment; MAX_SEGMENTS],
    pub count: u32,
    pub hinge: f32,
    pub length: f32,
    pub root: Vec2,
    pub turn: f32,
    pub bend: f32,
    pub skew: f32,
    pub thickness: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfacePoint {
    pub position: Vec3,
    pub normal: Vec3,
    pub along: Vec3,
    pub across: Vec3,
}

pub fn sinc(x: f32) -> f32 {
    if x.abs() < 1.0e-3 {
        1.0 - x * x / 6.0
    } else {
        x.sin() / x
    }
}

pub fn direction(angle: f32) -> Vec2 {
    let (sin, cos) = angle.sin_cos();
    Vec2::new(cos, sin)
}

fn lift(point: Vec2, y: f32) -> Vec3 {
    Vec3::new(point.x, y, point.y)
}

#[derive(Clone, Copy, Debug)]
pub struct PathBuilder {
    shape: SheetShape,
    position: Vec2,
    angle: f32,
    length: f32,
}

impl PathBuilder {
    pub fn new(origin: Vec2, angle: f32, thickness: f32) -> Self {
        Self {
            shape: SheetShape {
                thickness,
                ..SheetShape::default()
            },
            position: origin,
            angle,
            length: 0.0,
        }
    }

    pub fn push(&mut self, curvature: f32, length: f32) {
        if length <= 0.0 {
            return;
        }
        let index = self.shape.count as usize;
        let Some(segment) = self.shape.segments.get_mut(index) else {
            return;
        };
        *segment = Segment {
            start: self.length,
            end: self.length + length,
            curvature,
            angle: self.angle,
            origin: self.position,
        };
        self.shape.count += 1;
        let half = curvature * length * 0.5;
        self.position += length * sinc(half) * direction(self.angle + half);
        self.angle += curvature * length;
        self.length += length;
    }

    pub fn length(&self) -> f32 {
        self.length
    }

    pub fn finish(self, length: f32, bend: f32, skew: f32) -> SheetShape {
        let mut shape = self.shape;
        if shape.count == 0 {
            shape.segments[0] = Segment {
                origin: self.position,
                angle: self.angle,
                ..Segment::default()
            };
        }
        shape.hinge = self.length.min(length);
        shape.length = length;
        shape.root = self.position;
        shape.turn = self.angle;
        shape.bend = bend;
        shape.skew = skew;
        shape
    }
}

impl SheetShape {
    pub fn edge_y(&self) -> f32 {
        if self.skew < 0.0 { -0.5 } else { 0.5 }
    }

    pub fn free_length(&self) -> f32 {
        (self.length - self.hinge).max(0.0)
    }

    pub fn section(&self, s: f32) -> (Vec2, f32) {
        let s = s.clamp(0.0, self.hinge);
        let last = (self.count.max(1) - 1) as usize;
        let mut segment = self.segments[0];
        for candidate in &self.segments[..=last] {
            if candidate.start <= s {
                segment = *candidate;
            }
        }
        let local = (s - segment.start).max(0.0);
        let half = segment.curvature * local * 0.5;
        let position = segment.origin + local * sinc(half) * direction(segment.angle + half);
        (position, segment.angle + 2.0 * half)
    }

    pub fn arc_length(&self, param: f32) -> f32 {
        if param >= 1.0 {
            return self.hinge + (param - 1.0).clamp(0.0, 1.0) * self.free_length();
        }
        let scaled = param.max(0.0) * MAX_SEGMENTS as f32;
        let index = (scaled.floor() as usize).min(MAX_SEGMENTS - 1);
        if index >= self.count as usize {
            return self.hinge;
        }
        let segment = self.segments[index];
        let end = segment.end.min(self.hinge);
        segment.start + (scaled - index as f32) * (end - segment.start).max(0.0)
    }

    pub fn point(&self, s: f32, y: f32) -> SurfacePoint {
        let s = s.clamp(0.0, self.length);
        if s <= self.hinge {
            let (position, angle) = self.section(s);
            let tangent = direction(angle);
            return SurfacePoint {
                position: lift(position, y),
                normal: Vec3::new(-tangent.y, 0.0, tangent.x),
                along: Vec3::new(tangent.x, 0.0, tangent.y),
                across: Vec3::Y,
            };
        }
        let a = s - self.hinge;
        let (sin_skew, cos_skew) = self.skew.sin_cos();
        let edge = self.edge_y();
        let tangent = direction(self.turn);
        let forward = Vec3::new(tangent.x, 0.0, tangent.y);
        let up = Vec3::new(-tangent.y, 0.0, tangent.x);
        let bend_axis = cos_skew * forward + sin_skew * Vec3::Y;
        let fold_axis = -sin_skew * forward + cos_skew * Vec3::Y;
        let q = a * cos_skew + (y - edge) * sin_skew;
        let r = -a * sin_skew + (y - edge) * cos_skew;
        let base = lift(self.root, edge) + r * fold_axis;
        let (position, bent, normal) = if q > 0.0 && self.bend != 0.0 {
            let phi = self.bend * q;
            let (sin_phi, cos_phi) = phi.sin_cos();
            let half = sinc(phi * 0.5);
            (
                base + q * sinc(phi) * bend_axis + q * 0.5 * phi * half * half * up,
                cos_phi * bend_axis + sin_phi * up,
                cos_phi * up - sin_phi * bend_axis,
            )
        } else {
            (base + q * bend_axis, bend_axis, up)
        };
        SurfacePoint {
            position,
            normal,
            along: -sin_skew * fold_axis + cos_skew * bent,
            across: cos_skew * fold_axis + sin_skew * bent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_arc_ends_where_geometry_says() {
        let mut builder = PathBuilder::new(Vec2::ZERO, 0.0, 0.01);
        builder.push(1.0 / 0.2, 0.2 * std::f32::consts::FRAC_PI_2);
        builder.push(0.0, 0.5);
        let shape = builder.finish(1.0, 0.0, 0.0);
        let (corner, angle) = shape.section(0.2 * std::f32::consts::FRAC_PI_2);
        assert!(corner.distance(Vec2::new(0.2, 0.2)) < 1e-5, "{corner}");
        assert!((angle - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        let end = shape.point(shape.length, 0.0).position;
        let straight = 1.0 - 0.2 * std::f32::consts::FRAC_PI_2;
        assert!(
            end.distance(Vec3::new(0.2, 0.0, 0.2 + straight)) < 1e-4,
            "{end}"
        );
    }

    #[test]
    fn bending_preserves_arc_length_and_unit_normals() {
        let builder = PathBuilder::new(Vec2::ZERO, 0.0, 0.01);
        let shape = builder.finish(0.7, 4.0, 0.4);
        let mut previous = shape.point(0.0, -0.2).position;
        let mut travelled = 0.0;
        let steps = 2000;
        for step in 1..=steps {
            let s = shape.length * step as f32 / steps as f32;
            let point = shape.point(s, -0.2);
            travelled += point.position.distance(previous);
            previous = point.position;
            assert!((point.normal.length() - 1.0).abs() < 1e-4);
            assert!(point.normal.dot(point.along).abs() < 1e-4);
            assert!(point.normal.dot(point.across).abs() < 1e-4);
        }
        assert!((travelled - shape.length).abs() < 1e-3, "{travelled}");
    }
}
