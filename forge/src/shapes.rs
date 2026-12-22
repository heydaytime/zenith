use std::f32::consts::TAU;

use zenith_core::glam::{Vec2, Vec3};
use zenith_core::mesh::{MeshData, Vertex};

fn faceted(triangles: &[[Vec3; 3]]) -> MeshData {
    let mut mesh = MeshData::default();
    for triangle in triangles {
        let [a, b, c] = *triangle;
        let normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
        let tangent = (b - a).normalize_or(Vec3::X);
        let bitangent = normal.cross(tangent);
        for corner in [a, b, c] {
            let uv = Vec2::new(corner.dot(tangent), corner.dot(bitangent)) * 0.5 + 0.5;
            mesh.indices.push(mesh.vertices.len() as u32);
            mesh.vertices.push(Vertex::new(corner, normal, uv));
        }
    }
    mesh.compute_tangents();
    mesh
}

fn from_faces(points: &[Vec3], faces: &[[usize; 3]]) -> MeshData {
    let triangles: Vec<[Vec3; 3]> = faces
        .iter()
        .map(|face| face.map(|index| points[index]))
        .collect();
    faceted(&triangles)
}

pub fn shard() -> MeshData {
    let points = [
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.32, 0.05, 0.0),
        Vec3::new(-0.1, 0.12, 0.3),
        Vec3::new(-0.22, -0.05, -0.24),
        Vec3::new(0.05, -0.62, 0.02),
    ];
    from_faces(
        &points,
        &[
            [0, 2, 1],
            [0, 3, 2],
            [0, 1, 3],
            [4, 1, 2],
            [4, 2, 3],
            [4, 3, 1],
        ],
    )
}

pub fn octahedron() -> MeshData {
    let points = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ];
    from_faces(
        &points,
        &[
            [2, 4, 0],
            [2, 0, 5],
            [2, 5, 1],
            [2, 1, 4],
            [3, 0, 4],
            [3, 5, 0],
            [3, 1, 5],
            [3, 4, 1],
        ],
    )
}

pub fn icosahedron() -> MeshData {
    let t = f32::midpoint(1.0, 5.0_f32.sqrt());
    let points: Vec<Vec3> = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ]
    .iter()
    .map(|point| Vec3::from(*point).normalize())
    .collect();
    from_faces(
        &points,
        &[
            [0, 11, 5],
            [0, 5, 1],
            [0, 1, 7],
            [0, 7, 10],
            [0, 10, 11],
            [1, 5, 9],
            [5, 11, 4],
            [11, 10, 2],
            [10, 7, 6],
            [7, 1, 8],
            [3, 9, 4],
            [3, 4, 2],
            [3, 2, 6],
            [3, 6, 8],
            [3, 8, 9],
            [4, 9, 5],
            [2, 4, 11],
            [6, 2, 10],
            [8, 6, 7],
            [9, 8, 1],
        ],
    )
}

const BOX_FACES: [(Vec3, Vec3, Vec3); 6] = [
    (Vec3::X, Vec3::NEG_Z, Vec3::Y),
    (Vec3::NEG_X, Vec3::Z, Vec3::Y),
    (Vec3::Y, Vec3::X, Vec3::NEG_Z),
    (Vec3::NEG_Y, Vec3::X, Vec3::Z),
    (Vec3::Z, Vec3::X, Vec3::Y),
    (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
];

pub fn rounded_box(radius: f32, steps: u32) -> MeshData {
    let radius = radius.clamp(1.0e-3, 0.5);
    let steps = steps.max(1);
    let bevel: Vec<f32> = (0..=steps)
        .map(|step| radius * step as f32 / steps as f32)
        .collect();
    let samples: Vec<f32> = bevel
        .iter()
        .map(|offset| -1.0 + offset)
        .chain(bevel.iter().rev().map(|offset| 1.0 - offset))
        .collect();
    let inner = 1.0 - radius;
    let stride = samples.len() as u32;
    let mut mesh = MeshData::default();
    for (normal, right, up) in BOX_FACES {
        let base = mesh.vertices.len() as u32;
        for &v in &samples {
            for &u in &samples {
                let point = normal + right * u + up * v;
                let core = point.clamp(Vec3::splat(-inner), Vec3::splat(inner));
                let direction = (point - core).normalize_or(normal);
                mesh.vertices.push(Vertex::new(
                    core + direction * radius,
                    direction,
                    Vec2::new(u, -v) * 0.5 + 0.5,
                ));
            }
        }
        for row in 0..stride - 1 {
            for column in 0..stride - 1 {
                let a = base + row * stride + column;
                let b = a + 1;
                let c = a + stride + 1;
                let d = a + stride;
                mesh.indices.extend_from_slice(&[a, b, c, a, c, d]);
            }
        }
    }
    mesh.compute_tangents();
    mesh
}

pub fn obelisk(taper: f32, cap: f32) -> MeshData {
    let top = 1.0 - cap;
    let corners = |y: f32, half: f32| {
        [
            Vec3::new(-half, y, -half),
            Vec3::new(half, y, -half),
            Vec3::new(half, y, half),
            Vec3::new(-half, y, half),
        ]
    };
    let [a, b, c, d] = corners(-1.0, 1.0);
    let [e, f, g, h] = corners(top, taper);
    let apex = Vec3::Y;
    faceted(&[
        [a, b, c],
        [a, c, d],
        [a, f, b],
        [a, e, f],
        [b, g, c],
        [b, f, g],
        [c, h, d],
        [c, g, h],
        [d, e, a],
        [d, h, e],
        [e, apex, f],
        [f, apex, g],
        [g, apex, h],
        [h, apex, e],
    ])
}

pub fn lathe(profile: &[Vec2], segments: u32) -> MeshData {
    let mut mesh = MeshData::default();
    let rows = profile.len() as u32;
    let mut length = 0.0;
    let mut lengths = Vec::with_capacity(profile.len());
    for (index, point) in profile.iter().enumerate() {
        if index > 0 {
            length += point.distance(profile[index - 1]);
        }
        lengths.push(length);
    }
    for segment in 0..=segments {
        let u = segment as f32 / segments as f32;
        let (sin, cos) = (u * TAU).sin_cos();
        for (index, point) in profile.iter().enumerate() {
            let previous = profile[index.saturating_sub(1)];
            let next = profile[(index + 1).min(profile.len() - 1)];
            let along = (next - previous).normalize_or(Vec2::Y);
            let outward = Vec2::new(along.y, -along.x);
            mesh.vertices.push(Vertex::new(
                Vec3::new(point.x * cos, point.y, point.x * sin),
                Vec3::new(outward.x * cos, outward.y, outward.x * sin).normalize_or(Vec3::Y),
                Vec2::new(u * 4.0, lengths[index] / length.max(1e-6)),
            ));
        }
    }
    for segment in 0..segments {
        for row in 0..rows - 1 {
            let a = segment * rows + row;
            let b = a + rows;
            mesh.indices
                .extend_from_slice(&[a, a + 1, b, b, a + 1, b + 1]);
        }
    }
    mesh.compute_tangents();
    mesh
}

pub fn pedestal() -> MeshData {
    let profile = [
        Vec2::new(0.0, 0.0),
        Vec2::new(1.25, 0.0),
        Vec2::new(1.25, 0.12),
        Vec2::new(1.18, 0.16),
        Vec2::new(0.98, 0.18),
        Vec2::new(0.92, 0.24),
        Vec2::new(0.72, 0.30),
        Vec2::new(0.62, 0.40),
        Vec2::new(0.58, 1.02),
        Vec2::new(0.66, 1.08),
        Vec2::new(0.82, 1.12),
        Vec2::new(0.86, 1.18),
        Vec2::new(0.84, 1.22),
        Vec2::new(0.0, 1.22),
    ];
    lathe(&profile, 96)
}

pub fn ring(radius: f32, width: f32, height: f32, segments: u32) -> MeshData {
    let inner = radius - width * 0.5;
    let outer = radius + width * 0.5;
    let profile = [
        Vec2::new(inner, 0.0),
        Vec2::new(outer, 0.0),
        Vec2::new(outer, height),
        Vec2::new(inner, height),
        Vec2::new(inner, 0.0),
    ];
    lathe(&profile, segments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed_and_outward(mesh: &MeshData) {
        let center = mesh
            .vertices
            .iter()
            .fold(Vec3::ZERO, |sum, vertex| sum + Vec3::from(vertex.position))
            / mesh.vertices.len() as f32;
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] =
                triangle.map(|index| Vec3::from(mesh.vertices[index as usize].position));
            let normal = (b - a).cross(c - a);
            assert!(
                normal.dot((a + b + c) / 3.0 - center) > 0.0,
                "inward face {triangle:?}"
            );
        }
    }

    #[test]
    fn convex_shapes_wind_outward() {
        for mesh in [
            shard(),
            octahedron(),
            icosahedron(),
            rounded_box(0.08, 2),
            obelisk(0.6, 0.08),
        ] {
            closed_and_outward(&mesh);
            for vertex in &mesh.vertices {
                assert_eq!(vertex.tangent[3].abs(), 1.0);
            }
        }
    }

    #[test]
    fn lathe_normals_point_away_from_the_axis() {
        let mesh = pedestal();
        let column: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|vertex| (0.35..1.05).contains(&vertex.position[1]))
            .collect();
        assert_eq!(column.len(), 97 * 2);
        for vertex in column {
            let position = Vec3::from(vertex.position);
            let radial = Vec3::new(position.x, 0.0, position.z);
            assert!(radial.dot(Vec3::from(vertex.normal)) > 0.0);
        }
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] =
                triangle.map(|index| Vec3::from(mesh.vertices[index as usize].position));
            let face = (b - a).cross(c - a);
            let normal = Vec3::from(mesh.vertices[triangle[0] as usize].normal);
            if face.length() > 1e-6 {
                assert!(face.dot(normal) > -1e-6, "face against its normals");
            }
        }
    }
}
