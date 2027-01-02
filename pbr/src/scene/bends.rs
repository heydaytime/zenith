use zenith_core::Gpu;
use zenith_core::glam::Vec3;
use zenith_core::mesh::MeshData;
use zenith_core::texture::memory::TrackedBuffer;

use super::geometry::MeshRecord;
use crate::error::PbrError;

pub const BEND_ROWS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BendId(pub(crate) u32);

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuBend {
    rest: u32,
    out: u32,
    count: u32,
    step: f32,
    rows: [[f32; 4]; BEND_ROWS],
}

#[derive(Debug)]
pub(crate) struct Bent {
    pub(crate) mesh: u32,
    pub(crate) program: u32,
    pub(crate) vertices: u32,
    pub(crate) uniform: TrackedBuffer,
    bend: GpuBend,
}

fn spacing(mesh: &MeshData) -> f32 {
    let (triangles, _) = mesh.indices.as_chunks::<3>();
    let corner = |index: u32| Vec3::from(mesh.vertices[index as usize].position);
    let area: f32 = triangles
        .iter()
        .map(|[a, b, c]| {
            let a = corner(*a);
            (corner(*b) - a).cross(corner(*c) - a).length() * 0.5
        })
        .sum();
    (2.0 * area / triangles.len().max(1) as f32)
        .sqrt()
        .max(1.0e-5)
}

fn rows_of(rows: &[[f32; 4]]) -> Result<[[f32; 4]; BEND_ROWS], PbrError> {
    let mut padded = [[0.0; 4]; BEND_ROWS];
    padded
        .get_mut(..rows.len())
        .ok_or(PbrError::TooMany {
            what: "bend rows",
            max: BEND_ROWS as u32,
        })?
        .copy_from_slice(rows);
    Ok(padded)
}

impl Bent {
    pub(crate) fn new(
        gpu: &Gpu,
        program: BendId,
        mesh: &MeshData,
        rest: &MeshRecord,
        placed: (u32, u32),
        rows: &[[f32; 4]],
    ) -> Result<Self, PbrError> {
        let (id, out) = placed;
        let bent = Self {
            mesh: id,
            program: program.0,
            vertices: rest.vertex_count,
            uniform: gpu.uniform_buffer::<GpuBend>("pbr.bend"),
            bend: GpuBend {
                rest: rest.base_vertex as u32,
                out,
                count: rest.vertex_count,
                step: spacing(mesh),
                rows: rows_of(rows)?,
            },
        };
        bent.upload(gpu);
        Ok(bent)
    }

    fn upload(&self, gpu: &Gpu) {
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&self.bend));
    }

    pub(crate) fn set_rows(&mut self, gpu: &Gpu, rows: &[[f32; 4]]) -> Result<(), PbrError> {
        self.bend.rows = rows_of(rows)?;
        self.upload(gpu);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_padded_and_bounded() {
        let padded = rows_of(&[[1.0; 4], [2.0; 4]]).unwrap();
        assert_eq!(padded[1], [2.0; 4]);
        assert_eq!(padded[2], [0.0; 4]);
        assert!(rows_of(&[[0.0; 4]; BEND_ROWS + 1]).is_err());
    }
}
