use std::cell::{Cell, RefCell};

use glam::UVec2;

use super::io::{TargetDesc, TargetId};
use super::plan::{PhysicalDesc, PhysicalRef, Plan, PlannedTarget};
use crate::Gpu;
use crate::texture::memory::{MemoryCategory, TrackedTexture};

#[derive(Debug)]
struct PhysicalTexture {
    texture: TrackedTexture,
    view: wgpu::TextureView,
    mip_views: Vec<wgpu::TextureView>,
}

impl Drop for PhysicalTexture {
    fn drop(&mut self) {
        self.texture.destroy();
    }
}

fn create(gpu: &Gpu, desc: &PhysicalDesc) -> PhysicalTexture {
    let texture = gpu.texture(
        &wgpu::TextureDescriptor {
            label: Some(desc.label),
            size: wgpu::Extent3d {
                width: desc.extent.x,
                height: desc.extent.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: desc.mips,
            sample_count: desc.samples,
            dimension: wgpu::TextureDimension::D2,
            format: desc.format,
            usage: desc.usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        MemoryCategory::RenderTargets,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some(desc.label),
        ..Default::default()
    });
    let mip_views = (0..desc.mips)
        .map(|mip| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some(desc.label),
                base_mip_level: mip,
                mip_level_count: Some(1),
                ..Default::default()
            })
        })
        .collect();
    PhysicalTexture {
        texture,
        view,
        mip_views,
    }
}

#[derive(Debug)]
pub struct Targets {
    physical: Vec<PhysicalTexture>,
    descs: Vec<PhysicalDesc>,
    carried: Vec<bool>,
    slots: Vec<PlannedTarget>,
    parity: usize,
    frames_since_build: u64,
    auditing: Cell<bool>,
    history_reads: RefCell<Vec<TargetId>>,
}

impl Targets {
    pub(crate) fn build(gpu: &Gpu, plan: &Plan, previous: Option<Self>) -> Self {
        let (mut kept, parity) = previous.map_or_else(
            || (Vec::new(), 0),
            |previous| {
                let parity = previous.parity;
                (previous.carry(plan), parity)
            },
        );
        let carried: Vec<bool> = (0..plan.physical.len())
            .map(|index| kept.get(index).is_some_and(Option::is_some))
            .collect();
        let physical = plan
            .physical
            .iter()
            .enumerate()
            .map(|(index, desc)| {
                kept.get_mut(index)
                    .and_then(Option::take)
                    .unwrap_or_else(|| create(gpu, desc))
            })
            .collect();
        Self {
            parity: if carried.contains(&true) { parity } else { 0 },
            carried,
            physical,
            descs: plan.physical.clone(),
            slots: plan.targets.clone(),
            frames_since_build: 0,
            auditing: Cell::new(false),
            history_reads: RefCell::new(Vec::new()),
        }
    }

    fn carry(self, plan: &Plan) -> Vec<Option<PhysicalTexture>> {
        let Self {
            physical,
            descs,
            slots,
            ..
        } = self;
        let mut old: Vec<Option<PhysicalTexture>> = physical.into_iter().map(Some).collect();
        let mut kept: Vec<Option<PhysicalTexture>> = plan.physical.iter().map(|_| None).collect();
        for slot in &plan.targets {
            let PhysicalRef::Pair { textures, .. } = slot.physical else {
                continue;
            };
            let matching = slots.iter().find_map(|candidate| match candidate.physical {
                PhysicalRef::Pair { textures: from, .. }
                    if candidate.desc.label == slot.desc.label
                        && from.iter().zip(textures).all(|(old_index, new_index)| {
                            descs.get(*old_index) == plan.physical.get(new_index)
                        }) =>
                {
                    Some(from)
                }
                _ => None,
            });
            if let Some(from) = matching {
                for (old_index, new_index) in from.into_iter().zip(textures) {
                    if kept[new_index].is_none() {
                        kept[new_index] = old[old_index].take();
                    }
                }
            }
        }
        for slot in &plan.targets {
            let PhysicalRef::Single(index) = slot.physical else {
                continue;
            };
            if kept[index].is_none() {
                kept[index] = descs
                    .iter()
                    .zip(&mut old)
                    .filter(|(desc, _)| **desc == plan.physical[index])
                    .find_map(|(_, texture)| texture.take());
            }
        }
        kept
    }

    fn index_at(&self, id: TargetId, parity: usize) -> usize {
        match self.slots[id.index()].physical {
            PhysicalRef::Single(index) => index,
            PhysicalRef::Pair { textures, previous } => {
                textures[(parity + usize::from(previous)) % 2]
            }
        }
    }

    fn physical(&self, id: TargetId) -> &PhysicalTexture {
        if self.auditing.get() && self.is_history(id) {
            self.history_reads.borrow_mut().push(id);
        }
        &self.physical[self.index_at(id, self.parity)]
    }

    fn physical_at(&self, id: TargetId, parity: usize) -> &PhysicalTexture {
        &self.physical[self.index_at(id, parity)]
    }

    pub(crate) fn is_history(&self, id: TargetId) -> bool {
        matches!(self.slots[id.index()].physical, PhysicalRef::Pair { .. })
    }

    pub fn view(&self, id: TargetId) -> &wgpu::TextureView {
        &self.physical(id).view
    }

    pub fn mip_view(&self, id: TargetId, mip: u32) -> &wgpu::TextureView {
        &self.physical(id).mip_views[mip as usize]
    }

    pub fn desc(&self, id: TargetId) -> &TargetDesc {
        &self.slots[id.index()].desc
    }

    pub fn extent(&self, id: TargetId) -> UVec2 {
        self.slots[id.index()].extent
    }

    pub fn mip_count(&self, id: TargetId) -> u32 {
        self.slots[id.index()].mips
    }

    pub fn history_parity(&self) -> usize {
        self.parity
    }

    pub fn history_valid(&self, id: TargetId) -> bool {
        match self.slots[id.index()].physical {
            PhysicalRef::Single(_) => false,
            PhysicalRef::Pair { textures, .. } => {
                self.frames_since_build > 0 || self.carried[textures[0]]
            }
        }
    }

    pub(crate) fn begin_audit(&self) {
        self.history_reads.borrow_mut().clear();
        self.auditing.set(true);
    }

    pub(crate) fn end_audit(&self) -> Option<TargetId> {
        self.auditing.set(false);
        let reads = self.history_reads.borrow();
        let halves: Vec<(TargetId, PhysicalRef)> = reads
            .iter()
            .map(|id| (*id, self.slots[id.index()].physical))
            .collect();
        halves.iter().find_map(|(id, half)| {
            let PhysicalRef::Pair { textures, previous } = *half else {
                return None;
            };
            let partnered = halves.iter().any(|(_, other)| {
                *other
                    == PhysicalRef::Pair {
                        textures,
                        previous: !previous,
                    }
            });
            (!partnered).then_some(*id)
        })
    }

    pub(crate) fn advance(&mut self) {
        self.parity ^= 1;
        self.frames_since_build += 1;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ParityTargets<'a> {
    targets: &'a Targets,
    parity: usize,
}

impl<'a> ParityTargets<'a> {
    pub fn view(&self, id: TargetId) -> &'a wgpu::TextureView {
        &self.targets.physical_at(id, self.parity).view
    }
}

#[derive(Clone, Debug)]
pub struct ByParity<T>([T; 2]);

impl<T> ByParity<T> {
    pub(crate) fn build<E>(
        targets: &Targets,
        mut make: impl FnMut(ParityTargets<'_>) -> Result<T, E>,
    ) -> Result<Self, E> {
        let even = make(ParityTargets { targets, parity: 0 })?;
        let odd = make(ParityTargets { targets, parity: 1 })?;
        Ok(Self([even, odd]))
    }

    pub fn get(&self, targets: &Targets) -> &T {
        &self.0[targets.parity]
    }
}
