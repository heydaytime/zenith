use std::ops::Range;

use zenith_core::glam::{Affine3A, Vec3};
use zenith_core::mesh::MeshData;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, wgpu};

use super::geometry::MeshRecord;
use crate::error::PbrError;
use crate::pack::{Sphere, affine_rows};

pub(crate) const SETTLING_FRAMES: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SkinId(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct JointsId(u32);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Influence {
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuInfluence {
    joints: [u16; 4],
    weights: [u16; 4],
}

#[derive(Clone, Debug)]
struct Skin {
    rest: MeshRecord,
    vertices: u32,
    first_influence: u32,
    reach: Vec<(u16, Sphere)>,
}

#[derive(Clone, Debug)]
struct Posed {
    mesh: u32,
    source: u32,
    joints: u32,
    morphed: Option<u32>,
    swell: f32,
}

#[derive(Debug)]
pub(crate) struct Skins {
    sources: Vec<Skin>,
    poses: Vec<Range<usize>>,
    meshes: Vec<Posed>,
    joints: Vec<Affine3A>,
    rows: Vec<[[f32; 4]; 3]>,
    max_influences: u32,
    influence_cursor: u32,
    max_vertices: u32,
    vertex_cursor: u32,
    max_joints: u32,
    settling: u8,
    pub(crate) posed: bool,
    pub(crate) influence_buffer: TrackedBuffer,
    pub(crate) skinned_buffer: TrackedBuffer,
    pub(crate) joint_buffer: TrackedBuffer,
    pub(crate) previous_buffer: TrackedBuffer,
    pub(crate) count_buffer: TrackedBuffer,
}

fn reach(mesh: &MeshData, influences: &[Influence]) -> Vec<(u16, Sphere)> {
    let mut boxes: Vec<(u16, Vec3, Vec3)> = Vec::new();
    for (vertex, influence) in mesh.vertices.iter().zip(influences) {
        let position = Vec3::from(vertex.position);
        for (joint, weight) in influence.joints.into_iter().zip(influence.weights) {
            if weight <= 0.0 {
                continue;
            }
            match boxes.iter_mut().find(|(known, _, _)| *known == joint) {
                Some((_, low, high)) => {
                    *low = low.min(position);
                    *high = high.max(position);
                }
                None => boxes.push((joint, position, position)),
            }
        }
    }
    boxes
        .into_iter()
        .map(|(joint, low, high)| {
            let sphere = Sphere {
                center: (low + high) * 0.5,
                radius: low.distance(high) * 0.5,
            };
            (joint, sphere)
        })
        .collect()
}

pub(crate) fn surround(spheres: impl Iterator<Item = Sphere>) -> Option<Sphere> {
    let (low, high) = spheres
        .map(|sphere| (sphere.center - sphere.radius, sphere.center + sphere.radius))
        .reduce(|(low, high), (next_low, next_high)| (low.min(next_low), high.max(next_high)))?;
    Some(Sphere {
        center: (low + high) * 0.5,
        radius: low.distance(high) * 0.5,
    })
}

impl Skins {
    pub(crate) fn new(gpu: &Gpu, max_vertices: u32, max_joints: u32) -> Self {
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let buffer = |label, count: u32, size: usize| {
            gpu.buffer(
                label,
                u64::from(count.max(1)) * size as u64,
                storage,
                MemoryCategory::Meshes,
            )
        };
        Self {
            sources: Vec::new(),
            poses: Vec::new(),
            meshes: Vec::new(),
            joints: Vec::with_capacity(max_joints as usize),
            rows: Vec::with_capacity(max_joints as usize),
            max_influences: max_vertices,
            influence_cursor: 0,
            max_vertices,
            vertex_cursor: 0,
            max_joints,
            settling: 0,
            posed: false,
            influence_buffer: buffer("pbr.influences", max_vertices, size_of::<GpuInfluence>()),
            skinned_buffer: buffer("pbr.skinned", max_vertices, size_of::<[u32; 3]>()),
            joint_buffer: buffer("pbr.joints", max_joints, size_of::<[[f32; 4]; 3]>()),
            previous_buffer: buffer(
                "pbr.previous_positions",
                max_vertices,
                size_of::<[f32; 4]>(),
            ),
            count_buffer: gpu.uniform_buffer::<[u32; 4]>("pbr.skinned_count"),
        }
    }

    pub(crate) fn add(
        &mut self,
        gpu: &Gpu,
        rest: MeshRecord,
        mesh: &MeshData,
        influences: &[Influence],
    ) -> Result<SkinId, PbrError> {
        let vertices = mesh.vertices.len() as u32;
        if influences.len() != mesh.vertices.len() {
            return Err(PbrError::InfluenceCount {
                vertices,
                influences: influences.len() as u32,
            });
        }
        let free = self.max_influences - self.influence_cursor;
        if vertices > free {
            return Err(PbrError::PoolFull {
                what: "skin influence",
                requested: vertices,
                free,
            });
        }
        let packed: Vec<GpuInfluence> = influences
            .iter()
            .map(|influence| GpuInfluence {
                joints: influence.joints,
                weights: influence
                    .weights
                    .map(|weight| (weight.clamp(0.0, 1.0) * 65_535.0).round() as u16),
            })
            .collect();
        gpu.queue.write_buffer(
            &self.influence_buffer,
            u64::from(self.influence_cursor) * size_of::<GpuInfluence>() as u64,
            bytemuck::cast_slice(&packed),
        );
        self.sources.push(Skin {
            rest,
            vertices,
            first_influence: self.influence_cursor,
            reach: reach(mesh, influences),
        });
        self.influence_cursor += vertices;
        Ok(SkinId(self.sources.len() as u32 - 1))
    }

    pub(crate) fn add_joints(&mut self, count: u32) -> Result<JointsId, PbrError> {
        let used = self.joints.len() as u32;
        if count > self.max_joints - used {
            return Err(PbrError::TooMany {
                what: "joints",
                max: self.max_joints,
            });
        }
        let first = self.joints.len();
        let end = first + count as usize;
        self.joints.resize(end, Affine3A::IDENTITY);
        self.rows.resize(end, affine_rows(&Affine3A::IDENTITY));
        self.poses.push(first..end);
        self.posed = true;
        Ok(JointsId(self.poses.len() as u32 - 1))
    }

    pub(crate) fn set_joints(
        &mut self,
        joints: JointsId,
        transforms: &[Affine3A],
    ) -> Result<(), PbrError> {
        let range = self.poses[joints.0 as usize].clone();
        if transforms.len() != range.len() {
            return Err(PbrError::JointCount {
                expected: range.len() as u32,
                given: transforms.len() as u32,
            });
        }
        for (row, transform) in self.rows[range.clone()].iter_mut().zip(transforms) {
            *row = affine_rows(transform);
        }
        self.joints[range].copy_from_slice(transforms);
        self.posed = true;
        Ok(())
    }

    pub(crate) fn add_mesh(
        &mut self,
        gpu: &Gpu,
        skin: SkinId,
        joints: JointsId,
        mesh: u32,
        morphed: Option<(u32, u32)>,
    ) -> Result<MeshRecord, PbrError> {
        let source = &self.sources[skin.0 as usize];
        let rest = morphed.map_or(source.rest.base_vertex as u32, |(_, vertex)| vertex);
        let free = self.max_vertices - self.vertex_cursor;
        if source.vertices > free {
            return Err(PbrError::PoolFull {
                what: "skinned vertex",
                requested: source.vertices,
                free,
            });
        }
        let first = self.poses[joints.0 as usize].start as u32;
        let links: Vec<[u32; 3]> = (source.first_influence..)
            .zip(rest..)
            .take(source.vertices as usize)
            .map(|(influence, vertex)| [influence, first, vertex])
            .collect();
        gpu.queue.write_buffer(
            &self.skinned_buffer,
            u64::from(self.vertex_cursor) * size_of::<[u32; 3]>() as u64,
            bytemuck::cast_slice(&links),
        );
        let record = MeshRecord {
            base_vertex: self.vertex_cursor as i32,
            ..source.rest
        };
        self.vertex_cursor += source.vertices;
        gpu.queue.write_buffer(
            &self.count_buffer,
            0,
            bytemuck::bytes_of(&[self.vertex_cursor, 0, 0, 0]),
        );
        self.meshes.push(Posed {
            mesh,
            source: skin.0,
            joints: joints.0,
            morphed: morphed.map(|(mesh, _)| mesh),
            swell: 0.0,
        });
        self.posed = true;
        Ok(record)
    }

    pub(crate) fn take_from_end(&mut self, vertices: u32) -> Result<u32, PbrError> {
        let free = self.max_vertices - self.vertex_cursor;
        if vertices > free {
            return Err(PbrError::PoolFull {
                what: "skinned vertex",
                requested: vertices,
                free,
            });
        }
        self.max_vertices -= vertices;
        Ok(self.max_vertices)
    }

    pub(crate) fn swell(&mut self, morphed: u32, swell: f32) {
        for posed in &mut self.meshes {
            if posed.morphed == Some(morphed) {
                posed.swell = swell;
                self.posed = true;
            }
        }
    }

    pub(crate) fn moving(&self) -> u32 {
        if self.settling > 0 {
            self.vertex_cursor
        } else {
            0
        }
    }

    pub(crate) fn upload(&mut self, gpu: &Gpu, mut moved: impl FnMut(u32, Sphere)) {
        self.settling = self.settling.saturating_sub(1);
        if !self.posed {
            return;
        }
        self.posed = false;
        self.settling = SETTLING_FRAMES;
        gpu.queue
            .write_buffer(&self.joint_buffer, 0, bytemuck::cast_slice(&self.rows));
        for skinned in &self.meshes {
            let joints = &self.joints[self.poses[skinned.joints as usize].clone()];
            let spheres = self.sources[skinned.source as usize]
                .reach
                .iter()
                .filter_map(|(joint, sphere)| {
                    let sphere = Sphere {
                        radius: sphere.radius + skinned.swell,
                        ..*sphere
                    };
                    Some(sphere.transformed(joints.get(usize::from(*joint))?))
                });
            if let Some(sphere) = surround(spheres) {
                moved(skinned.mesh, sphere);
            }
        }
    }
}
