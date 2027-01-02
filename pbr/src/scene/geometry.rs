use zenith_core::glam::{Affine3A, Mat4, Vec3, Vec4};
use zenith_core::mesh::{MeshData, Vertex};
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, wgpu};

use crate::cascades::CASCADES;
use crate::cull::Frustum;
use crate::error::PbrError;
use crate::material::Hand;
use crate::pack::{Sphere, affine_rows, f16_bits, max_scale, pack_unorm4, srgb_encode, unorm8};

pub const VIEWS: usize = 1 + CASCADES;
pub const CAMERA_VIEW: usize = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MeshId(pub(crate) u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MaterialId(pub(crate) u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BatchId(pub(crate) u32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshRecord {
    pub first_index: u32,
    pub index_count: u32,
    pub vertex_count: u32,
    pub base_vertex: i32,
    pub sphere: Sphere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Batch {
    pub mesh: MeshId,
    pub material: MaterialId,
    pub first: u32,
    pub count: u32,
    pub capacity: u32,
    pub shadows: bool,
    pub seen: bool,
    pub drawn: bool,
    pub hand: Hand,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuInstance {
    rows: [[f32; 4]; 3],
    base_color: u32,
    emissive: u32,
    surface: u32,
    ids: u32,
}

impl GpuInstance {
    fn group(&self) -> usize {
        (self.ids >> 16) as usize
    }

    fn transform(&self) -> Affine3A {
        let [x, y, z] = self.rows.map(Vec4::from);
        Affine3A::from_mat4(Mat4::from_cols(x, y, z, Vec4::W).transpose())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub transform: Affine3A,
    pub group: u16,
    pub base_color: [f32; 4],
    pub emissive: [f32; 3],
    pub emissive_strength: f32,
    pub metallic: f32,
    pub roughness: f32,
}

impl Instance {
    pub fn new(transform: Affine3A) -> Self {
        Self {
            transform,
            group: 0,
            base_color: [1.0; 4],
            emissive: [0.0; 3],
            emissive_strength: 0.0,
            metallic: 1.0,
            roughness: 1.0,
        }
    }

    fn pack(&self, material: MaterialId) -> GpuInstance {
        let [r, g, b, a] = self.base_color;
        let [er, eg, eb] = self.emissive;
        GpuInstance {
            rows: affine_rows(&self.transform),
            base_color: pack_unorm4([srgb_encode(r), srgb_encode(g), srgb_encode(b), a]),
            emissive: pack_unorm4([srgb_encode(er), srgb_encode(eg), srgb_encode(eb), 0.0]),
            surface: unorm8(self.metallic)
                | unorm8(self.roughness) << 8
                | u32::from(f16_bits(self.emissive_strength)) << 16,
            ids: material.0 | u32::from(self.group) << 16,
        }
    }
}

#[derive(Debug)]
pub(crate) struct Geometry {
    pub(crate) vertices: TrackedBuffer,
    pub(crate) indices: TrackedBuffer,
    vertex_cursor: u32,
    index_cursor: u32,
    vertex_capacity: u32,
    index_capacity: u32,
    pub(crate) meshes: Vec<MeshRecord>,
    pub(crate) batches: Vec<Batch>,
    pub(crate) draw_order: Vec<u32>,
    instances: Vec<GpuInstance>,
    local_spheres: Vec<Sphere>,
    instance_cursor: u32,
    pub(crate) max_instances: u32,
    pub(crate) instance_buffer: TrackedBuffer,
    dirty: Option<(u32, u32)>,
    pub(crate) moved: bool,
    previous: Vec<GpuInstance>,
    previous_stale: Option<(u32, u32)>,
    pub(crate) previous_buffer: TrackedBuffer,
    groups: Vec<Affine3A>,
    group_rows: Vec<[[f32; 4]; 3]>,
    group_scales: Vec<f32>,
    groups_dirty: bool,
    groups_settling: bool,
    pub(crate) group_buffer: TrackedBuffer,
    visible: Vec<u32>,
    pub(crate) counts: Vec<[u32; VIEWS]>,
    pub(crate) visible_buffer: TrackedBuffer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GeometryLimits {
    pub vertices: u32,
    pub indices: u32,
    pub instances: u32,
    pub batches: u32,
    pub groups: u32,
    pub skinned: u32,
    pub traced: bool,
}

impl Geometry {
    pub(crate) fn new(gpu: &Gpu, limits: GeometryLimits) -> Self {
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let bytes = |count: u32, size: usize| u64::from(count.max(1)) * size as u64;
        let instances = limits.instances as usize;
        let traced = if limits.traced {
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::BLAS_INPUT
        } else {
            wgpu::BufferUsages::empty()
        };
        Self {
            vertices: gpu.buffer(
                "pbr.vertices",
                bytes(limits.vertices + limits.skinned.max(1), size_of::<Vertex>()),
                storage | wgpu::BufferUsages::VERTEX | traced,
                MemoryCategory::Meshes,
            ),
            indices: gpu.buffer(
                "pbr.indices",
                bytes(limits.indices, size_of::<u32>()),
                wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST | traced,
                MemoryCategory::Meshes,
            ),
            vertex_cursor: limits.skinned.max(1),
            index_cursor: 0,
            vertex_capacity: limits.vertices + limits.skinned.max(1),
            index_capacity: limits.indices,
            meshes: Vec::new(),
            batches: Vec::with_capacity(limits.batches as usize),
            draw_order: Vec::with_capacity(limits.batches as usize),
            instances: vec![GpuInstance::default(); instances],
            local_spheres: vec![
                Sphere {
                    center: Vec3::ZERO,
                    radius: 0.0
                };
                instances
            ],
            instance_cursor: 0,
            max_instances: limits.instances,
            instance_buffer: gpu.buffer(
                "pbr.instances",
                bytes(limits.instances, size_of::<GpuInstance>()),
                storage,
                MemoryCategory::Buffers,
            ),
            dirty: None,
            moved: true,
            previous: vec![GpuInstance::default(); instances],
            previous_stale: None,
            previous_buffer: gpu.buffer(
                "pbr.previous_instances",
                bytes(limits.instances, size_of::<GpuInstance>()),
                storage,
                MemoryCategory::Buffers,
            ),
            groups: vec![Affine3A::IDENTITY; limits.groups.max(1) as usize],
            group_rows: vec![affine_rows(&Affine3A::IDENTITY); 2 * limits.groups.max(1) as usize],
            group_scales: vec![1.0; limits.groups.max(1) as usize],
            groups_dirty: true,
            groups_settling: false,
            group_buffer: gpu.buffer(
                "pbr.groups",
                2 * bytes(limits.groups, size_of::<[[f32; 4]; 3]>()),
                storage,
                MemoryCategory::Buffers,
            ),
            visible: vec![0; instances * VIEWS],
            counts: Vec::with_capacity(limits.batches as usize),
            visible_buffer: gpu.buffer(
                "pbr.visible",
                bytes(limits.instances, size_of::<u32>()) * VIEWS as u64,
                storage,
                MemoryCategory::Buffers,
            ),
        }
    }

    pub(crate) fn add_mesh(&mut self, gpu: &Gpu, mesh: &MeshData) -> Result<MeshId, PbrError> {
        let vertex_count = mesh.vertices.len() as u32;
        let index_count = mesh.indices.len() as u32;
        if self.vertex_cursor + vertex_count > self.vertex_capacity {
            return Err(PbrError::PoolFull {
                what: "vertex",
                requested: vertex_count,
                free: self.vertex_capacity - self.vertex_cursor,
            });
        }
        if self.index_cursor + index_count > self.index_capacity {
            return Err(PbrError::PoolFull {
                what: "index",
                requested: index_count,
                free: self.index_capacity - self.index_cursor,
            });
        }
        let vertex_offset = u64::from(self.vertex_cursor) * size_of::<Vertex>() as u64;
        let index_offset = u64::from(self.index_cursor) * size_of::<u32>() as u64;
        gpu.queue.write_buffer(
            &self.vertices,
            vertex_offset,
            bytemuck::cast_slice(&mesh.vertices),
        );
        gpu.queue.write_buffer(
            &self.indices,
            index_offset,
            bytemuck::cast_slice(&mesh.indices),
        );
        let bounds = mesh.bounding_sphere();
        self.meshes.push(MeshRecord {
            first_index: self.index_cursor,
            index_count,
            vertex_count,
            base_vertex: self.vertex_cursor as i32,
            sphere: Sphere {
                center: bounds.center,
                radius: bounds.radius,
            },
        });
        self.vertex_cursor += vertex_count;
        self.index_cursor += index_count;
        Ok(MeshId(self.meshes.len() as u32 - 1))
    }

    pub(crate) fn adopt(&mut self, record: MeshRecord) -> MeshId {
        self.meshes.push(record);
        MeshId(self.meshes.len() as u32 - 1)
    }

    pub(crate) fn reshape(&mut self, mesh: u32, sphere: Sphere) {
        self.meshes[mesh as usize].sphere = sphere;
        for batch in self.batches.iter().filter(|batch| batch.mesh.0 == mesh) {
            for slot in batch.first as usize..(batch.first + batch.count) as usize {
                self.local_spheres[slot] = sphere.transformed(&self.instances[slot].transform());
            }
        }
    }

    pub(crate) fn add_batch(
        &mut self,
        mesh: MeshId,
        material: MaterialId,
        capacity: u32,
        shadows: bool,
        material_order: &dyn Fn(MaterialId) -> u32,
    ) -> Result<BatchId, PbrError> {
        if self.batches.len() == self.batches.capacity() {
            return Err(PbrError::TooMany {
                what: "batches",
                max: self.batches.capacity() as u32,
            });
        }
        let free = self.max_instances - self.instance_cursor;
        if capacity > free {
            return Err(PbrError::InstanceBudget {
                requested: capacity,
                free,
            });
        }
        self.batches.push(Batch {
            mesh,
            material,
            first: self.instance_cursor,
            count: 0,
            capacity,
            shadows,
            seen: true,
            drawn: true,
            hand: Hand::Kept,
        });
        self.counts.push([0; VIEWS]);
        self.instance_cursor += capacity;
        self.draw_order.push(self.batches.len() as u32 - 1);
        let batches = &self.batches;
        self.draw_order.sort_by_key(|index| {
            let batch = batches[*index as usize];
            (
                material_order(batch.material),
                batch.material.0,
                batch.mesh.0,
            )
        });
        Ok(BatchId(self.batches.len() as u32 - 1))
    }

    fn widen(range: Option<(u32, u32)>, slot: u32) -> (u32, u32) {
        match range {
            Some((start, end)) => (start.min(slot), end.max(slot + 1)),
            None => (slot, slot + 1),
        }
    }

    fn write(&mut self, slot: u32, batch: &Batch, instance: &Instance) -> Result<(), PbrError> {
        if usize::from(instance.group) >= self.groups.len() {
            return Err(PbrError::TooMany {
                what: "transform groups",
                max: self.groups.len() as u32,
            });
        }
        let mesh = self.meshes[batch.mesh.0 as usize];
        self.instances[slot as usize] = instance.pack(batch.material);
        self.local_spheres[slot as usize] = mesh.sphere.transformed(&instance.transform);
        self.dirty = Some(Self::widen(self.dirty, slot));
        self.moved = true;
        Ok(())
    }

    pub(crate) fn push(&mut self, batch: BatchId, instance: &Instance) -> Result<u32, PbrError> {
        let record = self.batches[batch.0 as usize];
        if record.count == record.capacity {
            return Err(PbrError::BatchFull {
                capacity: record.capacity,
            });
        }
        let slot = record.first + record.count;
        self.write(slot, &record, instance)?;
        self.previous[slot as usize] = self.instances[slot as usize];
        self.previous_stale = Some(Self::widen(self.previous_stale, slot));
        self.batches[batch.0 as usize].count += 1;
        Ok(record.count)
    }

    pub(crate) fn set(
        &mut self,
        batch: BatchId,
        index: u32,
        instance: &Instance,
    ) -> Result<(), PbrError> {
        let record = self.batches[batch.0 as usize];
        if index >= record.count {
            return Err(PbrError::NoInstance {
                index,
                count: record.count,
            });
        }
        self.write(record.first + index, &record, instance)
    }

    pub(crate) fn truncate(&mut self, batch: BatchId, count: u32) {
        let record = &mut self.batches[batch.0 as usize];
        self.moved |= count < record.count;
        record.count = record.count.min(count);
    }

    pub(crate) fn set_group(&mut self, group: u16, transform: Affine3A) -> Result<(), PbrError> {
        let slot = self
            .groups
            .get_mut(usize::from(group))
            .ok_or(PbrError::TooMany {
                what: "transform groups",
                max: self.group_scales.len() as u32,
            })?;
        *slot = transform;
        self.group_rows[usize::from(group)] = affine_rows(&transform);
        self.group_scales[usize::from(group)] = max_scale(&transform);
        self.groups_dirty = true;
        self.moved = true;
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn placement(&self, slot: u32) -> Affine3A {
        let instance = &self.instances[slot as usize];
        self.groups[instance.group()] * instance.transform()
    }

    pub(crate) fn cull(&mut self, views: &[Frustum; VIEWS]) {
        let stride = self.max_instances as usize;
        for (batch, counts) in self.batches.iter().zip(self.counts.iter_mut()) {
            *counts = [0; VIEWS];
            let range = batch.first as usize..(batch.first + batch.count) as usize;
            let first = if batch.drawn { CAMERA_VIEW } else { 1 };
            let tested = if batch.shadows { VIEWS } else { 1 };
            for slot in range {
                let group = self.instances[slot].group();
                let local = self.local_spheres[slot];
                let sphere = Sphere {
                    center: self.groups[group].transform_point3(local.center),
                    radius: local.radius * self.group_scales[group],
                };
                for (view, frustum) in views.iter().enumerate().take(tested).skip(first) {
                    if frustum.contains(&sphere) {
                        let index = view * stride + batch.first as usize + counts[view] as usize;
                        self.visible[index] = slot as u32;
                        counts[view] += 1;
                    }
                }
            }
        }
    }

    pub(crate) fn upload(&mut self, gpu: &Gpu) {
        let offset = |start: u32| u64::from(start) * size_of::<GpuInstance>() as u64;
        if let Some((start, end)) = self.previous_stale.take() {
            let range = start as usize..end as usize;
            gpu.queue.write_buffer(
                &self.previous_buffer,
                offset(start),
                bytemuck::cast_slice(&self.previous[range]),
            );
        }
        if let Some((start, end)) = self.dirty.take() {
            let range = start as usize..end as usize;
            gpu.queue.write_buffer(
                &self.instance_buffer,
                offset(start),
                bytemuck::cast_slice(&self.instances[range.clone()]),
            );
            self.previous[range.clone()].copy_from_slice(&self.instances[range]);
            self.previous_stale = Some((start, end));
        }
        if self.groups_dirty || self.groups_settling {
            gpu.queue.write_buffer(
                &self.group_buffer,
                0,
                bytemuck::cast_slice(&self.group_rows),
            );
            let count = self.groups.len();
            self.group_rows.copy_within(..count, count);
            self.groups_settling = self.groups_dirty;
            self.groups_dirty = false;
        }
        let used = self.instance_cursor as usize;
        if used == 0 {
            return;
        }
        let stride = self.max_instances as usize;
        for view in 0..VIEWS {
            let start = view * stride;
            gpu.queue.write_buffer(
                &self.visible_buffer,
                (start * size_of::<u32>()) as u64,
                bytemuck::cast_slice(&self.visible[start..start + used]),
            );
        }
    }

    pub(crate) fn instance_count(&self) -> u32 {
        self.batches.iter().map(|batch| batch.count).sum()
    }

    pub(crate) fn visible_count(&self, view: usize) -> u32 {
        self.counts.iter().map(|counts| counts[view]).sum()
    }
}
