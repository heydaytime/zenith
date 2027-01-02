use std::num::NonZeroU32;

use zenith_core::mesh::Vertex;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, shader, wgpu};

use super::PbrConfig;
use super::geometry::{Geometry, MeshRecord};
use crate::layouts::entry;
use crate::pack::affine_rows;

const CASTS: u8 = 1;
const SEEN: u8 = 2;
const MAPS: u32 = 2;

#[derive(Debug)]
pub(crate) struct Solid {
    size: wgpu::BlasTriangleGeometrySizeDescriptor,
    blas: wgpu::Blas,
    first_index: u32,
    first_vertex: u32,
    pub(crate) posed: bool,
}

impl Solid {
    fn new(gpu: &Gpu, mesh: &MeshRecord, posed: bool) -> Self {
        let size = wgpu::BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3,
            vertex_count: mesh.vertex_count,
            index_format: Some(wgpu::IndexFormat::Uint32),
            index_count: Some(mesh.index_count),
            flags: wgpu::AccelerationStructureGeometryFlags::NO_DUPLICATE_ANY_HIT_INVOCATION,
        };
        let blas = gpu.device.create_blas(
            &wgpu::CreateBlasDescriptor {
                label: Some("pbr.solid"),
                flags: if posed {
                    wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD
                } else {
                    wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE
                },
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            },
            wgpu::BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![size.clone()],
            },
        );
        Self {
            size,
            blas,
            first_index: mesh.first_index,
            first_vertex: mesh.base_vertex as u32,
            posed,
        }
    }

    pub(crate) fn build<'a>(&'a self, geometry: &'a Geometry) -> wgpu::BlasBuildEntry<'a> {
        wgpu::BlasBuildEntry {
            blas: &self.blas,
            geometry: wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry {
                size: &self.size,
                vertex_buffer: &geometry.vertices,
                first_vertex: self.first_vertex,
                vertex_stride: size_of::<Vertex>() as u64,
                index_buffer: Some(&geometry.indices),
                first_index: Some(self.first_index),
                transform_buffer: None,
                transform_buffer_offset: None,
            }]),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Rays {
    pub(crate) layout: wgpu::BindGroupLayout,
    pub(crate) tlas: wgpu::Tlas,
    pub(crate) solids: Vec<Solid>,
    by_mesh: Vec<Option<u32>>,
    used: usize,
    placed: Vec<[u32; 2]>,
    placed_buffer: TrackedBuffer,
    pub(crate) group: Option<wgpu::BindGroup>,
    posed_vertices: u32,
    pub(crate) placement: u64,
    pub(crate) pose: u64,
}

impl Rays {
    pub(crate) fn new(gpu: &Gpu, config: &PbrConfig) -> Self {
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let max_instances = config.max_instances.max(1);
        let max_materials = config.max_materials.max(1);
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("pbr.rays"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: fragment,
                        ty: wgpu::BindingType::AccelerationStructure {
                            vertex_return: false,
                        },
                        count: None,
                    },
                    shader::storage_entry(1, fragment, true),
                    shader::storage_entry(2, fragment, true),
                    shader::storage_entry(3, fragment, true),
                    wgpu::BindGroupLayoutEntry {
                        count: NonZeroU32::new(max_materials * MAPS),
                        ..shader::texture_entry(4, fragment)
                    },
                ],
            });
        Self {
            layout,
            tlas: gpu.device.create_tlas(&wgpu::CreateTlasDescriptor {
                label: Some("pbr.world"),
                max_instances,
                flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            }),
            solids: Vec::new(),
            by_mesh: Vec::new(),
            used: 0,
            placed: vec![[0; 2]; max_instances as usize],
            placed_buffer: gpu.buffer(
                "pbr.placed",
                u64::from(max_instances) * size_of::<[u32; 2]>() as u64,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                MemoryCategory::Buffers,
            ),
            group: None,
            posed_vertices: config.max_skinned_vertices,
            placement: 0,
            pose: 0,
        }
    }

    pub(crate) fn bind<'a>(
        &mut self,
        gpu: &Gpu,
        geometry: &Geometry,
        blank: &'a wgpu::TextureView,
        materials: impl Iterator<Item = [&'a wgpu::TextureView; 2]>,
    ) {
        let mut maps: Vec<&wgpu::TextureView> = materials.flatten().collect();
        if maps.is_empty() {
            maps.push(blank);
        }
        self.group = Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pbr.rays"),
            layout: &self.layout,
            entries: &[
                entry(0, self.tlas.as_binding()),
                entry(1, geometry.vertices.as_entire_binding()),
                entry(2, geometry.indices.as_entire_binding()),
                entry(3, self.placed_buffer.as_entire_binding()),
                entry(4, wgpu::BindingResource::TextureViewArray(&maps)),
            ],
        }));
    }

    fn solid(&mut self, gpu: &Gpu, geometry: &Geometry, mesh: u32) -> Option<usize> {
        let record = &geometry.meshes[mesh as usize];
        if record.index_count < 3 {
            return None;
        }
        if self.by_mesh.len() < geometry.meshes.len() {
            self.by_mesh.resize(geometry.meshes.len(), None);
        }
        if let Some(solid) = self.by_mesh[mesh as usize] {
            return Some(solid as usize);
        }
        let solid = self.solids.len();
        self.by_mesh[mesh as usize] = Some(solid as u32);
        self.solids.push(Solid::new(
            gpu,
            record,
            (record.base_vertex as u32) < self.posed_vertices,
        ));
        Some(solid)
    }

    pub(crate) fn place(&mut self, gpu: &Gpu, geometry: &Geometry, masked: impl Fn(u32) -> bool) {
        let mut next = 0;
        for batch in geometry
            .batches
            .iter()
            .filter(|batch| batch.count > 0 && (batch.shadows || batch.seen))
        {
            let Some(solid) = self.solid(gpu, geometry, batch.mesh.0) else {
                continue;
            };
            let solid = &self.solids[solid];
            let flags = if masked(batch.material.0) {
                wgpu::AccelerationStructureInstanceFlags::FORCE_NO_OPAQUE
            } else {
                wgpu::AccelerationStructureInstanceFlags::FORCE_OPAQUE
            };
            let flag = |on: bool, bit: u8| if on { bit } else { 0 };
            let mask = flag(batch.shadows, CASTS) | flag(batch.seen, SEEN);
            for slot in batch.first..batch.first + batch.count {
                let world = geometry.placement(slot);
                let volume = world.matrix3.determinant();
                if volume == 0.0 || !volume.is_finite() {
                    continue;
                }
                self.placed[slot as usize] = [solid.first_index, solid.first_vertex];
                self.tlas[next] = Some(wgpu::TlasInstance::new(
                    &solid.blas,
                    bytemuck::cast(affine_rows(&world)),
                    slot,
                    mask,
                    0,
                    flags,
                ));
                next += 1;
            }
        }
        for stale in next..self.used {
            self.tlas[stale] = None;
        }
        self.used = next;
        self.placement += 1;
        gpu.queue
            .write_buffer(&self.placed_buffer, 0, bytemuck::cast_slice(&self.placed));
    }
}
