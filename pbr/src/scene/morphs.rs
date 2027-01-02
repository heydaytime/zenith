use zenith_core::glam::Vec3;
use zenith_core::mesh::MeshData;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, wgpu};

use super::geometry::MeshRecord;
use super::skins::SETTLING_FRAMES;
use crate::error::PbrError;
use crate::pack::Sphere;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MorphId(u32);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MorphTarget {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuDelta {
    target: u16,
    normal_z: i16,
    normal_xy: [i16; 2],
    position: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuMorph {
    rest: u32,
    out: u32,
    count: u32,
    pad: u32,
}

#[derive(Debug)]
pub(crate) struct Morph {
    rest: MeshRecord,
    reach: Vec<f32>,
    pub(crate) starts: TrackedBuffer,
    pub(crate) deltas: TrackedBuffer,
}

#[derive(Debug)]
pub(crate) struct Morphed {
    mesh: u32,
    source: usize,
    posed: bool,
    settling: u8,
    current: Vec<f32>,
    pub(crate) vertices: u32,
    pub(crate) uniform: TrackedBuffer,
    pub(crate) weights: TrackedBuffer,
}

#[derive(Debug, Default)]
pub(crate) struct Morphs {
    sources: Vec<Morph>,
    pub(crate) meshes: Vec<Morphed>,
}

fn sparse(vertices: usize, targets: &[MorphTarget]) -> (Vec<u32>, Vec<GpuDelta>) {
    let mut starts = Vec::with_capacity(vertices + 1);
    let mut deltas = Vec::new();
    for vertex in 0..vertices {
        starts.push(deltas.len() as u32);
        for (target, shape) in targets.iter().enumerate() {
            let position = shape.positions[vertex];
            let normal = shape.normals.get(vertex).copied().unwrap_or_default();
            let [x, y, z] = normal
                .map(|part| (part * 0.5).clamp(-1.0, 1.0) * f32::from(i16::MAX))
                .map(|part| part.round() as i16);
            if Vec3::from(position) != Vec3::ZERO || [x, y, z] != [0; 3] {
                deltas.push(GpuDelta {
                    target: target as u16,
                    normal_z: z,
                    normal_xy: [x, y],
                    position,
                });
            }
        }
    }
    starts.push(deltas.len() as u32);
    (starts, deltas)
}

impl Morphs {
    pub(crate) fn add(
        &mut self,
        gpu: &Gpu,
        rest: MeshRecord,
        mesh: &MeshData,
        targets: &[MorphTarget],
    ) -> Result<MorphId, PbrError> {
        let vertices = mesh.vertices.len();
        for target in targets {
            let normals = target.normals.len();
            if target.positions.len() != vertices || (normals != 0 && normals != vertices) {
                return Err(PbrError::MorphTarget {
                    vertices: vertices as u32,
                    given: if target.positions.len() == vertices {
                        normals as u32
                    } else {
                        target.positions.len() as u32
                    },
                });
            }
        }
        if targets.len() > usize::from(u16::MAX) {
            return Err(PbrError::TooMany {
                what: "morph targets",
                max: u32::from(u16::MAX),
            });
        }
        let (starts, mut deltas) = sparse(vertices, targets);
        if deltas.is_empty() {
            deltas.push(bytemuck::Zeroable::zeroed());
        }
        let bytes = (deltas.len() * size_of::<GpuDelta>()) as u64;
        let most = gpu.device.limits().max_storage_buffer_binding_size;
        if bytes > most {
            return Err(PbrError::PoolFull {
                what: "morph",
                requested: deltas.len() as u32,
                free: (most / size_of::<GpuDelta>() as u64) as u32,
            });
        }
        let filled = |label, bytes: &[u8]| {
            let buffer = gpu.buffer(
                label,
                bytes.len() as u64,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                MemoryCategory::Meshes,
            );
            gpu.queue.write_buffer(&buffer, 0, bytes);
            buffer
        };
        self.sources.push(Morph {
            rest,
            reach: targets
                .iter()
                .map(|target| {
                    target
                        .positions
                        .iter()
                        .map(|delta| Vec3::from(*delta).length())
                        .fold(0.0, f32::max)
                })
                .collect(),
            starts: filled("pbr.morph.starts", bytemuck::cast_slice(&starts)),
            deltas: filled("pbr.morph.deltas", bytemuck::cast_slice(&deltas)),
        });
        Ok(MorphId(self.sources.len() as u32 - 1))
    }

    pub(crate) fn source(&self, morphed: &Morphed) -> &Morph {
        &self.sources[morphed.source]
    }

    pub(crate) fn vertices(&self, morph: MorphId) -> u32 {
        self.sources[morph.0 as usize].rest.vertex_count
    }

    pub(crate) fn add_mesh(
        &mut self,
        gpu: &Gpu,
        morph: MorphId,
        mesh: u32,
        out: u32,
    ) -> MeshRecord {
        let source = &self.sources[morph.0 as usize];
        let uniform = gpu.uniform_buffer::<GpuMorph>("pbr.morph");
        gpu.queue.write_buffer(
            &uniform,
            0,
            bytemuck::bytes_of(&GpuMorph {
                rest: source.rest.base_vertex as u32,
                out,
                count: source.rest.vertex_count,
                pad: 0,
            }),
        );
        self.meshes.push(Morphed {
            mesh,
            source: morph.0 as usize,
            posed: true,
            settling: 0,
            current: Vec::new(),
            vertices: source.rest.vertex_count,
            uniform,
            weights: gpu.buffer(
                "pbr.morph.weights",
                (source.reach.len().max(1) * size_of::<f32>()) as u64,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                MemoryCategory::Meshes,
            ),
        });
        MeshRecord {
            base_vertex: out as i32,
            ..source.rest
        }
    }

    pub(crate) fn set_weights(
        &mut self,
        gpu: &Gpu,
        mesh: u32,
        weights: &[f32],
    ) -> Result<Option<(Sphere, f32)>, PbrError> {
        let morphed = self
            .meshes
            .iter_mut()
            .find(|morphed| morphed.mesh == mesh)
            .ok_or(PbrError::MorphWeights {
                expected: 0,
                given: weights.len() as u32,
            })?;
        let source = &self.sources[morphed.source];
        if weights.len() != source.reach.len() {
            return Err(PbrError::MorphWeights {
                expected: source.reach.len() as u32,
                given: weights.len() as u32,
            });
        }
        if morphed.current == weights {
            return Ok(None);
        }
        morphed.current.clear();
        morphed.current.extend_from_slice(weights);
        gpu.queue
            .write_buffer(&morphed.weights, 0, bytemuck::cast_slice(weights));
        morphed.posed = true;
        let swell: f32 = weights
            .iter()
            .zip(&source.reach)
            .map(|(weight, reach)| weight.abs() * reach)
            .sum();
        let rest = source.rest.sphere;
        let sphere = Sphere {
            radius: rest.radius + swell,
            ..rest
        };
        Ok(Some((sphere, swell)))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn posed(&self) -> bool {
        self.meshes.iter().any(|morphed| morphed.posed)
    }

    pub(crate) fn advance(&mut self) {
        for morphed in &mut self.meshes {
            morphed.settling = if std::mem::take(&mut morphed.posed) {
                SETTLING_FRAMES
            } else {
                morphed.settling.saturating_sub(1)
            };
        }
    }
}

impl Morphed {
    pub(crate) fn moving(&self) -> bool {
        self.settling > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_vertices_that_move_are_kept() {
        let still = [0.0; 3];
        let targets = [
            MorphTarget {
                positions: vec![still, [1.0, 0.0, 0.0], still],
                normals: Vec::new(),
            },
            MorphTarget {
                positions: vec![still, [0.0, 2.0, 0.0], still],
                normals: vec![still, still, [0.0, 0.0, -2.0]],
            },
        ];
        let (starts, deltas) = sparse(3, &targets);
        assert_eq!(starts, [0, 0, 2, 3]);
        assert_eq!(
            deltas.iter().map(|delta| delta.target).collect::<Vec<_>>(),
            [0, 1, 1]
        );
        assert_eq!(deltas[2].normal_z, -i16::MAX);
        assert_eq!(size_of::<GpuDelta>(), 20);
    }
}
