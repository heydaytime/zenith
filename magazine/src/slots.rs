use zenith_core::assets::{AssetServer, LoadState, TextureHandle, TextureOptions};
use zenith_core::{SlotProblem, ZenithError};

use crate::book::{MAX_LEAVES, SheetKind};
use crate::packing::FaceLook;

pub const FRONT_OUTSIDE: u32 = 0;
pub const FRONT_INSIDE: u32 = 1;
pub const SPINE: u32 = 2;
pub const BACK_OUTSIDE: u32 = 3;
pub const BACK_INSIDE: u32 = 4;
pub const FIRST_LEAF: u32 = 16;
const COVER_SLOTS: usize = 5;
pub const SLOT_COUNT: usize = COVER_SLOTS + 2 * MAX_LEAVES as usize;
const SLOT_RANGES: &str = "a slot of 0-4 for the covers and spine or 16-143 for leaf faces";
const OUTSIDE_GLOSS: f32 = 1.0;
const INSIDE_GLOSS: f32 = 0.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Top,
    Bottom,
}

pub fn index(slot: u32) -> Option<usize> {
    match slot {
        FRONT_OUTSIDE..=BACK_INSIDE => Some(slot as usize),
        _ if (FIRST_LEAF..FIRST_LEAF + 2 * MAX_LEAVES).contains(&slot) => {
            Some(COVER_SLOTS + (slot - FIRST_LEAF) as usize)
        }
        _ => None,
    }
}

fn slot_at(index: usize) -> u32 {
    if index < COVER_SLOTS {
        index as u32
    } else {
        FIRST_LEAF + (index - COVER_SLOTS) as u32
    }
}

pub fn faces(kind: SheetKind) -> [Option<u32>; 2] {
    match kind {
        SheetKind::FrontCover => [Some(FRONT_OUTSIDE), Some(FRONT_INSIDE)],
        SheetKind::Leaf(leaf) => [Some(FIRST_LEAF + 2 * leaf), Some(FIRST_LEAF + 2 * leaf + 1)],
        SheetKind::BackCover => [Some(BACK_INSIDE), Some(BACK_OUTSIDE)],
        SheetKind::Spine => [None, Some(SPINE)],
    }
}

pub fn sheet_of(slot: u32) -> Option<(SheetKind, Face)> {
    match slot {
        FRONT_OUTSIDE => Some((SheetKind::FrontCover, Face::Top)),
        FRONT_INSIDE => Some((SheetKind::FrontCover, Face::Bottom)),
        SPINE => Some((SheetKind::Spine, Face::Bottom)),
        BACK_OUTSIDE => Some((SheetKind::BackCover, Face::Bottom)),
        BACK_INSIDE => Some((SheetKind::BackCover, Face::Top)),
        _ if (FIRST_LEAF..FIRST_LEAF + 2 * MAX_LEAVES).contains(&slot) => {
            let offset = slot - FIRST_LEAF;
            let face = if offset.is_multiple_of(2) {
                Face::Top
            } else {
                Face::Bottom
            };
            Some((SheetKind::Leaf(offset / 2), face))
        }
        _ => None,
    }
}

fn gloss(slot: Option<u32>) -> f32 {
    match slot {
        Some(FRONT_OUTSIDE | BACK_OUTSIDE | SPINE) => OUTSIDE_GLOSS,
        Some(FRONT_INSIDE | BACK_INSIDE) => INSIDE_GLOSS,
        _ => 0.0,
    }
}

#[derive(Debug)]
pub struct Slots {
    handles: [Option<TextureHandle>; SLOT_COUNT],
    replaced: [Option<TextureHandle>; SLOT_COUNT],
    changed: bool,
}

impl Default for Slots {
    fn default() -> Self {
        Self {
            handles: [None; SLOT_COUNT],
            replaced: [None; SLOT_COUNT],
            changed: true,
        }
    }
}

impl Slots {
    pub fn bind(
        &mut self,
        assets: &mut AssetServer,
        slot: u32,
        path: &str,
    ) -> Result<(), ZenithError> {
        let Some(index) = index(slot) else {
            return Err(ZenithError::BadCommand {
                command: format!("bind_texture {slot}"),
                expected: SLOT_RANGES,
            });
        };
        let handle = assets.load_texture(path, TextureOptions::COLOR);
        let previous = self.handles[index].replace(handle);
        if previous == Some(handle) {
            return Ok(());
        }
        let superseded = match previous {
            Some(shown) if assets.texture_state(shown) == LoadState::Ready => {
                self.replaced[index].replace(shown)
            }
            _ => previous,
        };
        self.release(assets, superseded);
        Ok(())
    }

    pub fn unbind(&mut self, assets: &mut AssetServer, slot: u32) -> Result<(), ZenithError> {
        let Some(index) = index(slot) else {
            return Err(ZenithError::BadCommand {
                command: format!("unbind_texture {slot}"),
                expected: "a slot of 0-4 for the covers and spine or 16-143 for leaf faces",
            });
        };
        let previous = self.handles[index].take();
        self.release(assets, previous);
        let replaced = self.replaced[index].take();
        self.release(assets, replaced);
        Ok(())
    }

    pub fn settle(&mut self, assets: &mut AssetServer) {
        for index in 0..SLOT_COUNT {
            let loading = self.handles[index]
                .is_some_and(|handle| assets.texture_state(handle) == LoadState::Pending);
            if !loading && let Some(replaced) = self.replaced[index].take() {
                self.release(assets, Some(replaced));
            }
        }
    }

    fn release(&mut self, assets: &mut AssetServer, previous: Option<TextureHandle>) {
        if let Some(previous) = previous
            && !self.handles.contains(&Some(previous))
            && !self.replaced.contains(&Some(previous))
        {
            assets.release_texture(previous);
        }
        self.changed = true;
    }

    pub fn bound(&self, slot: u32) -> Result<TextureHandle, ZenithError> {
        let Some(index) = index(slot) else {
            return Err(ZenithError::BadCommand {
                command: format!("bound_texture {slot}"),
                expected: SLOT_RANGES,
            });
        };
        let problem = |problem| ZenithError::Slot { slot, problem };
        let handle = self.handles[index].ok_or(problem(SlotProblem::Unbound))?;
        match (0..SLOT_COUNT).find(|&other| {
            other != index
                && (self.handles[other] == Some(handle) || self.replaced[other] == Some(handle))
        }) {
            Some(other) => Err(problem(SlotProblem::Shared(slot_at(other)))),
            None => Ok(handle),
        }
    }

    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    pub fn shown(&self, assets: &AssetServer, slot: Option<u32>) -> Option<TextureHandle> {
        let index = slot.and_then(index)?;
        self.handles[index]
            .filter(|handle| assets.texture_state(*handle) == LoadState::Ready)
            .or(self.replaced[index])
    }

    pub fn loading(&self, assets: &AssetServer) -> bool {
        self.handles
            .iter()
            .flatten()
            .any(|handle| assets.texture_state(*handle) == LoadState::Pending)
    }

    pub fn looks(&self, assets: &AssetServer, kind: SheetKind) -> [FaceLook; 2] {
        faces(kind).map(|slot| FaceLook {
            textured: self.shown(assets, slot).is_some(),
            gloss: gloss(slot),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_slot_names_one_face_and_back() {
        let mut seen = [false; SLOT_COUNT];
        for slot in (0..5).chain(FIRST_LEAF..FIRST_LEAF + 2 * MAX_LEAVES) {
            let (kind, face) = sheet_of(slot).unwrap();
            let pair = faces(kind);
            let found = match face {
                Face::Top => pair[0],
                Face::Bottom => pair[1],
            };
            assert_eq!(found, Some(slot));
            let index = index(slot).unwrap();
            assert_eq!(slot_at(index), slot);
            assert!(!seen[index]);
            seen[index] = true;
        }
        assert!(seen.iter().all(|&taken| taken));
        assert_eq!(index(5), None);
        assert_eq!(index(FIRST_LEAF + 2 * MAX_LEAVES), None);
    }
}
