use zenith_core::wgpu;

use crate::FxError;

pub const ARRAY_STRIDE: u64 = 16;
pub const BYTES_PER_PARTICLE: u64 = 2 * ARRAY_STRIDE + LIST_STRIDE;
pub const LIST_STRIDE: u64 = 4;
pub const PAGE_OVERHEAD_BYTES: u64 = 32;
pub const WORKGROUP_SIZE: u32 = 256;
pub const VERTICES_PER_PARTICLE: u32 = 3;
pub const MAX_PARTICLES: u32 = 1 << 24;
pub const STORAGE_BUFFERS_PER_STAGE: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSpan {
    pub base: u32,
    pub count: u32,
}

impl PageSpan {
    pub fn workgroups(self) -> u32 {
        self.count.div_ceil(WORKGROUP_SIZE)
    }

    pub fn array_bytes(self) -> u64 {
        u64::from(self.count) * ARRAY_STRIDE
    }

    pub fn vertices(self) -> u32 {
        self.count * VERTICES_PER_PARTICLE
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParticleLayout {
    count: u32,
    page_capacity: u32,
    pages: Vec<PageSpan>,
}

fn require(limit: &'static str, granted: u64, needed: u64) -> Result<(), FxError> {
    if granted < needed {
        return Err(FxError::Limit {
            limit,
            granted,
            needed,
        });
    }
    Ok(())
}

impl ParticleLayout {
    pub fn plan(count: u32, limits: &wgpu::Limits) -> Result<Self, FxError> {
        if count == 0 || count > MAX_PARTICLES {
            return Err(FxError::Count {
                requested: count,
                max: MAX_PARTICLES,
            });
        }
        let page_capacity = Self::capacity_for(limits)?;
        let pages = (0..count.div_ceil(page_capacity))
            .map(|page| {
                let base = page * page_capacity;
                PageSpan {
                    base,
                    count: (count - base).min(page_capacity),
                }
            })
            .collect();
        Ok(Self {
            count,
            page_capacity,
            pages,
        })
    }

    pub fn capacity_for(limits: &wgpu::Limits) -> Result<u32, FxError> {
        let workgroup = u64::from(WORKGROUP_SIZE);
        require(
            "max_compute_workgroup_size_x",
            u64::from(limits.max_compute_workgroup_size_x),
            workgroup,
        )?;
        require(
            "max_compute_invocations_per_workgroup",
            u64::from(limits.max_compute_invocations_per_workgroup),
            workgroup,
        )?;
        require(
            "max_storage_buffers_per_shader_stage",
            u64::from(limits.max_storage_buffers_per_shader_stage),
            u64::from(STORAGE_BUFFERS_PER_STAGE),
        )?;
        require(
            "max_storage_buffers_in_vertex_stage",
            u64::from(limits.max_storage_buffers_in_vertex_stage),
            u64::from(STORAGE_BUFFERS_PER_STAGE),
        )?;
        let by_binding = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size)
            / ARRAY_STRIDE;
        let by_dispatch = u64::from(limits.max_compute_workgroups_per_dimension) * workgroup;
        let by_vertices = u64::from(u32::MAX / VERTICES_PER_PARTICLE);
        let capacity = by_binding.min(by_dispatch).min(by_vertices) / workgroup * workgroup;
        require(
            "max_storage_buffer_binding_size",
            limits.max_storage_buffer_binding_size,
            workgroup * ARRAY_STRIDE,
        )?;
        u32::try_from(capacity).map_err(|_| FxError::Limit {
            limit: "particles per page",
            granted: capacity,
            needed: u64::from(u32::MAX),
        })
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    pub fn page_capacity(&self) -> u32 {
        self.page_capacity
    }

    pub fn pages(&self) -> &[PageSpan] {
        &self.pages
    }

    pub fn gpu_bytes(&self) -> u64 {
        u64::from(self.count) * BYTES_PER_PARTICLE + self.pages.len() as u64 * PAGE_OVERHEAD_BYTES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn webgpu_core() -> wgpu::Limits {
        wgpu::Limits::default()
    }

    #[test]
    fn maximum_count_fits_webgpu_core_limits() {
        let limits = webgpu_core();
        let layout = ParticleLayout::plan(MAX_PARTICLES, &limits).unwrap();
        let covered: u32 = layout.pages().iter().map(|page| page.count).sum();
        assert_eq!(covered, MAX_PARTICLES);
        for page in layout.pages() {
            assert!(page.array_bytes() <= limits.max_storage_buffer_binding_size);
            assert!(page.array_bytes() <= limits.max_buffer_size);
            assert!(page.workgroups() <= limits.max_compute_workgroups_per_dimension);
            assert_eq!(page.vertices() / VERTICES_PER_PARTICLE, page.count);
        }
        assert_eq!(layout.pages().len(), 2);
        assert_eq!(layout.page_capacity(), 1 << 23);
    }

    #[test]
    fn pages_are_contiguous_and_workgroup_aligned() {
        let limits = wgpu::Limits {
            max_storage_buffer_binding_size: 1 << 20,
            ..webgpu_core()
        };
        let layout = ParticleLayout::plan(200_000, &limits).unwrap();
        assert_eq!(layout.page_capacity(), 65_536);
        let mut next = 0;
        for page in layout.pages() {
            assert_eq!(page.base, next);
            assert_eq!(page.base % WORKGROUP_SIZE, 0);
            next += page.count;
        }
        assert_eq!(next, 200_000);
        assert_eq!(layout.pages().len(), 4);
    }

    #[test]
    fn dispatch_limit_splits_pages() {
        let limits = wgpu::Limits {
            max_compute_workgroups_per_dimension: 100,
            ..webgpu_core()
        };
        let layout = ParticleLayout::plan(100_000, &limits).unwrap();
        assert_eq!(layout.page_capacity(), 25_600);
        assert!(layout.pages().iter().all(|page| page.workgroups() <= 100));
    }

    #[test]
    fn counts_and_small_devices_are_rejected() {
        let limits = webgpu_core();
        assert_eq!(
            ParticleLayout::plan(0, &limits),
            Err(FxError::Count {
                requested: 0,
                max: MAX_PARTICLES
            })
        );
        assert!(ParticleLayout::plan(MAX_PARTICLES + 1, &limits).is_err());
        let compat = wgpu::Limits {
            max_storage_buffers_in_vertex_stage: 0,
            ..webgpu_core()
        };
        assert!(matches!(
            ParticleLayout::plan(1, &compat),
            Err(FxError::Limit {
                limit: "max_storage_buffers_in_vertex_stage",
                ..
            })
        ));
    }

    #[test]
    fn memory_is_two_vec4_arrays_and_a_list_slot_per_particle() {
        let layout = ParticleLayout::plan(1_000_000, &webgpu_core()).unwrap();
        assert_eq!(layout.gpu_bytes(), 36_000_000 + PAGE_OVERHEAD_BYTES);
    }
}
