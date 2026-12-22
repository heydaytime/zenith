use std::f32::consts::{PI, TAU};

use zenith_core::glam::{Vec2, Vec3};
use zenith_core::mesh::{MeshData, Vertex};

const SEGMENTS: u32 = 160;
const STEPS_PER_SPAN: usize = 24;
const LIP_STEPS: usize = 10;
const TEXTURE_SPAN: f32 = 3.0;

fn spline(points: &[Vec2]) -> Vec<Vec2> {
    let Some((&first, &last)) = points.first().zip(points.last()) else {
        return Vec::new();
    };
    let at = |index: usize| points.get(index).copied().unwrap_or(last);
    let mut curve = vec![first];
    for index in 0..points.len().saturating_sub(1) {
        let before = points[index.saturating_sub(1)];
        let (from, to, after) = (at(index), at(index + 1), at(index + 2));
        for step in 1..=STEPS_PER_SPAN {
            let t = step as f32 / STEPS_PER_SPAN as f32;
            let (t2, t3) = (t * t, t * t * t);
            curve.push(
                0.5 * (2.0 * from
                    + (to - before) * t
                    + (2.0 * before - 5.0 * from + 4.0 * to - after) * t2
                    + (3.0 * from - before - 3.0 * to + after) * t3),
            );
        }
    }
    curve
}

fn outward(curve: &[Vec2], index: usize) -> Vec2 {
    let before = curve[index.saturating_sub(1)];
    let after = curve[(index + 1).min(curve.len() - 1)];
    let along = after - before;
    Vec2::new(along.y, -along.x).normalize_or(Vec2::X)
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub outside: Vec<Vec2>,
    pub inside: Vec<Vec2>,
}

impl Profile {
    pub fn vessel(shape: &[Vec2], wall: f32, rings: f32) -> Self {
        let mut outside = spline(shape);
        let height = outside.last().map_or(1.0, |lip| lip.y);
        for point in &mut outside {
            let middle = (point.y / height * 8.0).min((height - point.y) / height * 8.0);
            point.x += rings * (point.y * 26.0).sin() * middle.clamp(0.0, 1.0);
        }
        let mut inside: Vec<Vec2> = (0..outside.len())
            .rev()
            .map(|index| outside[index] - outward(&outside, index) * wall)
            .filter(|point| point.x > 0.02 && point.y > wall)
            .collect();
        if let Some((&rim, &drop)) = outside.last().zip(inside.first()) {
            let centre = rim.midpoint(drop);
            let lip = (1..LIP_STEPS).map(|step| {
                let turn = PI * step as f32 / LIP_STEPS as f32;
                centre + Vec2::from_angle(turn).rotate(rim - centre)
            });
            inside = lip.chain(inside).collect();
        }
        inside.push(Vec2::new(0.0, wall));
        Self { outside, inside }
    }

    pub fn solid(shape: &[Vec2]) -> Self {
        Self {
            outside: spline(shape),
            inside: Vec::new(),
        }
    }

    pub fn dipped(&self, line: f32) -> (Vec<Vec2>, Vec<Vec2>) {
        let bare = self
            .outside
            .iter()
            .position(|point| point.y >= line)
            .unwrap_or(0);
        let mut foot = vec![Vec2::ZERO];
        foot.extend(&self.outside[..=bare]);
        let mut glazed = self.outside[bare..].to_vec();
        glazed.extend(&self.inside);
        (foot, glazed)
    }
}

pub fn lathe(curve: &[Vec2]) -> MeshData {
    let mut mesh = MeshData::default();
    let mut length = 0.0;
    for (index, point) in curve.iter().enumerate() {
        length += point.distance(curve[index.saturating_sub(1)]);
        let normal = outward(curve, index);
        for segment in 0..=SEGMENTS {
            let turn = segment as f32 / SEGMENTS as f32;
            let (sin, cos) = (turn * TAU).sin_cos();
            mesh.vertices.push(Vertex::new(
                Vec3::new(point.x * sin, point.y, point.x * cos),
                Vec3::new(normal.x * sin, normal.y, normal.x * cos),
                Vec2::new(turn * 2.0, length / TEXTURE_SPAN),
            ));
        }
    }
    let stride = SEGMENTS + 1;
    for ring in 0..curve.len().saturating_sub(1) as u32 {
        for segment in 0..SEGMENTS {
            let lower = ring * stride + segment;
            let upper = lower + stride;
            mesh.indices
                .extend_from_slice(&[lower, lower + 1, upper + 1, lower, upper + 1, upper]);
        }
    }
    mesh.compute_tangents();
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bowl() -> Profile {
        Profile::vessel(
            &[
                Vec2::new(0.5, 0.0),
                Vec2::new(1.0, 0.5),
                Vec2::new(1.4, 1.0),
            ],
            0.1,
            0.0,
        )
    }

    #[test]
    fn every_triangle_faces_the_way_its_corners_do() {
        let (foot, glazed) = bowl().dipped(0.3);
        for mesh in [lathe(&foot), lathe(&glazed)] {
            let (triangles, rest) = mesh.indices.as_chunks::<3>();
            assert_eq!(rest, []);
            for corners in triangles {
                let [a, b, c] = corners.map(|index| mesh.vertices[index as usize]);
                let [pa, pb, pc] = [a, b, c].map(|vertex| Vec3::from(vertex.position));
                let face = (pb - pa).cross(pc - pa);
                let lit = Vec3::from(a.normal) + Vec3::from(b.normal) + Vec3::from(c.normal);
                assert!(face.length() < 1.0e-6 || face.dot(lit) > 0.0);
            }
        }
    }

    #[test]
    fn a_dipped_vessel_keeps_every_point_of_its_wall() {
        let profile = bowl();
        let (foot, glazed) = profile.dipped(0.3);
        assert_eq!(
            foot.len() + glazed.len(),
            profile.outside.len() + profile.inside.len() + 2
        );
        assert_eq!(foot.last(), glazed.first());
    }
}
