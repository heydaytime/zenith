use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};

use super::{MeshData, Vertex};

fn grid_indices(indices: &mut Vec<u32>, base: u32, columns: u32, rows: u32) {
    let stride = columns + 1;
    for row in 0..rows {
        for column in 0..columns {
            let a = base + row * stride + column;
            let b = a + 1;
            let c = a + stride + 1;
            let d = a + stride;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
}

fn finish(mut mesh: MeshData) -> MeshData {
    mesh.compute_tangents();
    mesh
}

pub fn uv_sphere(radius: f32, segments: u32, rings: u32) -> MeshData {
    let segments = segments.max(3);
    let rings = rings.max(2);
    let mut mesh = MeshData::default();
    for ring in 0..=rings {
        let v = ring as f32 / rings as f32;
        let (sin_theta, cos_theta) = (v * PI).sin_cos();
        for segment in 0..=segments {
            let u = segment as f32 / segments as f32;
            let (sin_phi, cos_phi) = (u * TAU).sin_cos();
            let normal = Vec3::new(sin_theta * sin_phi, cos_theta, sin_theta * cos_phi);
            mesh.vertices
                .push(Vertex::new(normal * radius, normal, Vec2::new(u, v)));
        }
    }
    let stride = segments + 1;
    for ring in 0..rings {
        for segment in 0..segments {
            let a = ring * stride + segment;
            let b = a + stride;
            let c = b + 1;
            let d = a + 1;
            if ring + 1 != rings {
                mesh.indices.extend_from_slice(&[a, b, c]);
            }
            if ring != 0 {
                mesh.indices.extend_from_slice(&[a, c, d]);
            }
        }
    }
    finish(mesh)
}

const CUBE_FACES: [(Vec3, Vec3, Vec3); 6] = [
    (Vec3::X, Vec3::NEG_Z, Vec3::Y),
    (Vec3::NEG_X, Vec3::Z, Vec3::Y),
    (Vec3::Y, Vec3::X, Vec3::NEG_Z),
    (Vec3::NEG_Y, Vec3::X, Vec3::Z),
    (Vec3::Z, Vec3::X, Vec3::Y),
    (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
];

fn cube_faces(subdivisions: u32, place: impl Fn(Vec3, Vec3) -> (Vec3, Vec3)) -> MeshData {
    let subdivisions = subdivisions.max(1);
    let mut mesh = MeshData::default();
    for (normal, right, up) in CUBE_FACES {
        let base = mesh.vertices.len() as u32;
        for row in 0..=subdivisions {
            let v = row as f32 / subdivisions as f32;
            for column in 0..=subdivisions {
                let u = column as f32 / subdivisions as f32;
                let point = normal + right * (u * 2.0 - 1.0) + up * (v * 2.0 - 1.0);
                let (position, vertex_normal) = place(point, normal);
                mesh.vertices
                    .push(Vertex::new(position, vertex_normal, Vec2::new(u, 1.0 - v)));
            }
        }
        grid_indices(&mut mesh.indices, base, subdivisions, subdivisions);
    }
    finish(mesh)
}

pub fn cube(half_extent: f32) -> MeshData {
    cube_faces(1, |point, normal| (point * half_extent, normal))
}

pub fn cube_sphere(radius: f32, subdivisions: u32) -> MeshData {
    cube_faces(subdivisions, |point, _| {
        let squared = point * point;
        let direction = Vec3::new(
            point.x
                * (1.0 - squared.y * 0.5 - squared.z * 0.5 + squared.y * squared.z / 3.0).sqrt(),
            point.y
                * (1.0 - squared.z * 0.5 - squared.x * 0.5 + squared.z * squared.x / 3.0).sqrt(),
            point.z
                * (1.0 - squared.x * 0.5 - squared.y * 0.5 + squared.x * squared.y / 3.0).sqrt(),
        )
        .normalize();
        (direction * radius, direction)
    })
}

pub fn plane(size: f32, subdivisions: u32) -> MeshData {
    let subdivisions = subdivisions.max(1);
    let mut mesh = MeshData::default();
    for row in 0..=subdivisions {
        let v = row as f32 / subdivisions as f32;
        for column in 0..=subdivisions {
            let u = column as f32 / subdivisions as f32;
            let position = Vec3::new((u - 0.5) * size, 0.0, (0.5 - v) * size);
            mesh.vertices
                .push(Vertex::new(position, Vec3::Y, Vec2::new(u, 1.0 - v)));
        }
    }
    grid_indices(&mut mesh.indices, 0, subdivisions, subdivisions);
    finish(mesh)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TorusKnot {
    pub radius: f32,
    pub tube: f32,
    pub segments: u32,
    pub sides: u32,
    pub p: u32,
    pub q: u32,
}

impl Default for TorusKnot {
    fn default() -> Self {
        Self {
            radius: 1.0,
            tube: 0.3,
            segments: 256,
            sides: 32,
            p: 2,
            q: 3,
        }
    }
}

fn knot_point(u: f32, knot: &TorusKnot) -> Vec3 {
    let ratio = knot.q as f32 / knot.p as f32 * u;
    let cs = ratio.cos();
    Vec3::new(
        knot.radius * (2.0 + cs) * 0.5 * u.cos(),
        knot.radius * (2.0 + cs) * 0.5 * u.sin(),
        knot.radius * ratio.sin() * 0.5,
    )
}

pub fn torus_knot(knot: &TorusKnot) -> MeshData {
    let segments = knot.segments.max(3);
    let sides = knot.sides.max(3);
    let mut mesh = MeshData::default();
    for segment in 0..=segments {
        let u = segment as f32 / segments as f32 * knot.p as f32 * TAU;
        let here = knot_point(u, knot);
        let ahead = knot_point(u + 0.01, knot);
        let tangent = ahead - here;
        let bitangent = tangent.cross(ahead + here).normalize();
        let normal = bitangent.cross(tangent).normalize();
        for side in 0..=sides {
            let v = side as f32 / sides as f32 * TAU;
            let offset = normal * (-knot.tube * v.cos()) + bitangent * (knot.tube * v.sin());
            mesh.vertices.push(Vertex::new(
                here + offset,
                offset.normalize(),
                Vec2::new(segment as f32 / segments as f32, side as f32 / sides as f32),
            ));
        }
    }
    let stride = sides + 1;
    for segment in 1..=segments {
        for side in 1..=sides {
            let a = stride * (segment - 1) + (side - 1);
            let b = stride * segment + (side - 1);
            let c = stride * segment + side;
            let d = stride * (segment - 1) + side;
            mesh.indices.extend_from_slice(&[a, b, d, b, c, d]);
        }
    }
    finish(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_outward_and_tangent(mesh: &MeshData) {
        assert!(
            mesh.indices
                .iter()
                .all(|index| (*index as usize) < mesh.vertices.len())
        );
        let mut checked = 0;
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let corners = triangle.map(|i| mesh.vertices[i as usize]);
            let [a, b, c] = corners.map(|vertex| Vec3::from(vertex.position));
            let face = (b - a).cross(c - a);
            if face.length() < 1.0e-9 {
                continue;
            }
            let normal: Vec3 = corners.iter().map(|vertex| Vec3::from(vertex.normal)).sum();
            assert!(face.dot(normal) > 0.0, "triangle {triangle:?} faces inward");
            checked += 1;
        }
        assert!(checked > 0);
        for vertex in &mesh.vertices {
            let tangent = Vec3::from_slice(&vertex.tangent[..3]);
            assert!((tangent.length() - 1.0).abs() < 1.0e-3);
            assert!(tangent.dot(Vec3::from(vertex.normal)).abs() < 1.0e-3);
            assert!((vertex.tangent[3].abs() - 1.0).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn generators_wind_outward_with_orthonormal_tangents() {
        assert_outward_and_tangent(&uv_sphere(1.0, 24, 12));
        assert_outward_and_tangent(&cube_sphere(2.0, 8));
        assert_outward_and_tangent(&cube(0.5));
        assert_outward_and_tangent(&plane(10.0, 4));
        assert_outward_and_tangent(&torus_knot(&TorusKnot::default()));
    }

    #[test]
    fn sphere_bounds_match_radius() {
        let sphere = cube_sphere(3.0, 6).bounding_sphere();
        assert!(sphere.center.length() < 1.0e-4);
        assert!((sphere.radius - 3.0).abs() < 1.0e-4);
        assert_eq!(cube(1.0).triangle_count(), 12);
    }
}
