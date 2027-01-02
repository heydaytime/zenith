mod generators;

pub use generators::{TorusKnot, cube, cube_sphere, plane, torus_knot, uv_sphere};

use glam::{Vec2, Vec3};

use crate::Gpu;
use crate::pick::{Aabb, Sphere};
use crate::texture::memory::{MemoryCategory, TrackedBuffer};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub tangent: [f32; 4],
    pub color: [u8; 4],
}

impl Vertex {
    pub const ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x3,
        2 => Float32x2,
        3 => Float32x4,
        4 => Unorm8x4,
    ];

    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &Self::ATTRIBUTES,
    };

    pub const BUFFERS: [Option<wgpu::VertexBufferLayout<'static>>; 1] = [Some(Self::LAYOUT)];

    pub fn new(position: Vec3, normal: Vec3, uv: Vec2) -> Self {
        Self {
            position: position.to_array(),
            normal: normal.to_array(),
            uv: uv.to_array(),
            tangent: [0.0; 4],
            color: [u8::MAX; 4],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl MeshData {
    pub fn bounds(&self) -> Aabb {
        Aabb::from_points(
            self.vertices
                .iter()
                .map(|vertex| Vec3::from(vertex.position)),
        )
    }

    pub fn bounding_sphere(&self) -> Sphere {
        let center = self.bounds().center();
        let radius = self
            .vertices
            .iter()
            .map(|vertex| Vec3::from(vertex.position).distance(center))
            .fold(0.0, f32::max);
        Sphere { center, radius }
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn compute_tangents(&mut self) {
        let mut tangents = vec![Vec3::ZERO; self.vertices.len()];
        let mut bitangents = vec![Vec3::ZERO; self.vertices.len()];
        for triangle in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| index as usize);
            let [pa, pb, pc] = [a, b, c].map(|index| Vec3::from(self.vertices[index].position));
            let [ua, ub, uc] = [a, b, c].map(|index| Vec2::from(self.vertices[index].uv));
            let (edge1, edge2) = (pb - pa, pc - pa);
            let (duv1, duv2) = (ub - ua, uc - ua);
            let determinant = duv1.x * duv2.y - duv2.x * duv1.y;
            if determinant.abs() < 1.0e-12 {
                continue;
            }
            let scale = determinant.recip();
            let tangent = (edge1 * duv2.y - edge2 * duv1.y) * scale;
            let bitangent = (edge2 * duv1.x - edge1 * duv2.x) * scale;
            for index in [a, b, c] {
                tangents[index] += tangent;
                bitangents[index] += bitangent;
            }
        }
        for ((vertex, tangent), bitangent) in self.vertices.iter_mut().zip(tangents).zip(bitangents)
        {
            let normal = Vec3::from(vertex.normal);
            let orthogonal = (tangent - normal * normal.dot(tangent)).try_normalize();
            let tangent = orthogonal.unwrap_or_else(|| normal.any_orthonormal_vector());
            let handedness = if normal.cross(tangent).dot(bitangent) < 0.0 {
                -1.0
            } else {
                1.0
            };
            vertex.tangent = tangent.extend(handedness).to_array();
        }
    }
}

#[derive(Debug)]
pub struct Mesh {
    pub vertices: TrackedBuffer,
    pub indices: TrackedBuffer,
    pub index_count: u32,
    pub bounds: Aabb,
    pub sphere: Sphere,
}

impl Mesh {
    pub fn upload(gpu: &Gpu, label: &str, data: &MeshData) -> Self {
        Self {
            vertices: gpu.buffer_init(
                label,
                bytemuck::cast_slice(&data.vertices),
                wgpu::BufferUsages::VERTEX,
                MemoryCategory::Meshes,
            ),
            indices: gpu.buffer_init(
                label,
                bytemuck::cast_slice(&data.indices),
                wgpu::BufferUsages::INDEX,
                MemoryCategory::Meshes,
            ),
            index_count: data.indices.len() as u32,
            bounds: data.bounds(),
            sphere: data.bounding_sphere(),
        }
    }

    pub fn bind(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
    }
}
