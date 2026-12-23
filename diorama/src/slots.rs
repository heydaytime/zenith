use zenith_core::assets::{AssetServer, LoadState, TextureHandle, TextureOptions};
use zenith_core::{SlotProblem, ZenithError};

pub const MAX_PICTURES: u32 = 256;
pub const FIRST_MASK: u32 = MAX_PICTURES;
pub const FIRST_SURFACE: u32 = 2 * MAX_PICTURES;
pub const SLOT_COUNT: usize = 3 * MAX_PICTURES as usize;
const SLOT_RANGES: &str =
    "a slot of 0-255 for the pictures, 256-511 for their masks or 512-767 for their surfaces";

#[derive(Debug)]
pub struct Slots {
    handles: [Option<TextureHandle>; SLOT_COUNT],
    changed: bool,
}

impl Default for Slots {
    fn default() -> Self {
        Self {
            handles: [None; SLOT_COUNT],
            changed: true,
        }
    }
}

fn index(command: &str, slot: u32) -> Result<usize, ZenithError> {
    let index = slot as usize;
    if index < SLOT_COUNT {
        Ok(index)
    } else {
        Err(ZenithError::BadCommand {
            command: format!("{command} {slot}"),
            expected: SLOT_RANGES,
        })
    }
}

impl Slots {
    pub fn bind(
        &mut self,
        assets: &mut AssetServer,
        slot: u32,
        path: &str,
    ) -> Result<(), ZenithError> {
        let index = index("bind_texture", slot)?;
        let handle = assets.load_texture(path, TextureOptions::DATA);
        let previous = self.handles[index].replace(handle);
        if previous != Some(handle) {
            self.release(assets, previous);
        }
        Ok(())
    }

    pub fn unbind(&mut self, assets: &mut AssetServer, slot: u32) -> Result<(), ZenithError> {
        let index = index("unbind_texture", slot)?;
        let previous = self.handles[index].take();
        self.release(assets, previous);
        Ok(())
    }

    fn release(&mut self, assets: &mut AssetServer, previous: Option<TextureHandle>) {
        if let Some(previous) = previous
            && !self.handles.contains(&Some(previous))
        {
            assets.release_texture(previous);
        }
        self.changed = true;
    }

    pub fn bound(&self, slot: u32) -> Result<TextureHandle, ZenithError> {
        let index = index("bound_texture", slot)?;
        let problem = |problem| ZenithError::Slot { slot, problem };
        let handle = self.handles[index].ok_or(problem(SlotProblem::Unbound))?;
        match (0..SLOT_COUNT).find(|&other| other != index && self.handles[other] == Some(handle)) {
            Some(other) => Err(problem(SlotProblem::Shared(other as u32))),
            None => Ok(handle),
        }
    }

    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    pub fn shown(&self, assets: &AssetServer, slot: u32) -> Option<TextureHandle> {
        self.handles[slot as usize]
            .filter(|handle| assets.texture_state(*handle) == LoadState::Ready)
    }

    pub fn loading(&self, assets: &AssetServer) -> bool {
        self.handles
            .iter()
            .flatten()
            .any(|handle| assets.texture_state(*handle) == LoadState::Pending)
    }
}
