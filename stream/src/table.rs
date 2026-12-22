use crate::pyramid::{Pyramid, TileId};

pub const NO_PAGE: u32 = u32::MAX;
const LEVEL_SHIFT: u32 = 16;
pub const MAX_PAGES: u32 = 1 << LEVEL_SHIFT;

pub const fn encode(level: u32, page: u32) -> u32 {
    (level << LEVEL_SHIFT) | page
}

pub const fn decode(entry: u32) -> Option<(u32, u32)> {
    if entry == NO_PAGE {
        None
    } else {
        Some((entry >> LEVEL_SHIFT, entry & (MAX_PAGES - 1)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageTable {
    pyramid: Pyramid,
    resident: Vec<u32>,
    resolved: Vec<u32>,
    dirty: u32,
}

impl PageTable {
    pub fn new(pyramid: &Pyramid) -> Self {
        let count = pyramid.tile_count() as usize;
        Self {
            pyramid: pyramid.clone(),
            resident: vec![NO_PAGE; count],
            resolved: vec![NO_PAGE; count],
            dirty: (1 << pyramid.levels()) - 1,
        }
    }

    pub fn resolved(&self, tile: TileId) -> Option<(u32, u32)> {
        decode(self.resolved[self.pyramid.index(tile) as usize])
    }

    pub fn page(&self, tile: TileId) -> Option<u32> {
        let page = self.resident[self.pyramid.index(tile) as usize];
        (page != NO_PAGE).then_some(page)
    }

    pub fn level_entries(&self, level: u32) -> &[u32] {
        let range = self.pyramid.level_range(level);
        &self.resolved[range.start as usize..range.end as usize]
    }

    pub fn take_dirty(&mut self) -> u32 {
        std::mem::take(&mut self.dirty)
    }

    pub fn mark_all_dirty(&mut self) {
        self.dirty = (1 << self.pyramid.levels()) - 1;
    }

    pub fn set(&mut self, tile: TileId, page: Option<u32>) {
        self.resident[self.pyramid.index(tile) as usize] = page.unwrap_or(NO_PAGE);
        self.resolve_subtree(tile);
    }

    fn resolve_subtree(&mut self, root: TileId) {
        for level in root.level..self.pyramid.levels() {
            let shift = level - root.level;
            let cols = self.pyramid.cols(level);
            let start = self.pyramid.level_range(level).start;
            for y in root.y << shift..(root.y + 1) << shift {
                for x in root.x << shift..(root.x + 1) << shift {
                    let index = (start + y * cols + x) as usize;
                    let own = self.resident[index];
                    self.resolved[index] = if own != NO_PAGE {
                        encode(level, own)
                    } else if level == 0 {
                        NO_PAGE
                    } else {
                        let parent = TileId::new(level, x, y).ancestor(level - 1);
                        self.resolved[self.pyramid.index(parent) as usize]
                    };
                }
            }
            self.dirty |= 1 << level;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> PageTable {
        PageTable::new(&Pyramid::new(3, 2, 1, 4, true, "t", "png").unwrap())
    }

    #[test]
    fn tiles_resolve_to_their_best_resident_ancestor() {
        let mut table = table();
        assert_eq!(table.take_dirty(), 0b111);
        let leaf = TileId::new(2, 5, 3);
        assert_eq!(table.resolved(leaf), None);
        table.set(TileId::new(0, 1, 0), Some(7));
        assert_eq!(table.take_dirty(), 0b111);
        assert_eq!(table.resolved(leaf), Some((0, 7)));
        assert_eq!(table.resolved(TileId::new(2, 3, 3)), None);
        table.set(TileId::new(1, 2, 1), Some(9));
        assert_eq!(table.take_dirty(), 0b110);
        assert_eq!(table.resolved(leaf), Some((1, 9)));
        assert_eq!(table.resolved(TileId::new(2, 7, 3)), Some((0, 7)));
        table.set(leaf, Some(3));
        assert_eq!(table.resolved(leaf), Some((2, 3)));
        table.set(TileId::new(1, 2, 1), None);
        assert_eq!(table.resolved(leaf), Some((2, 3)));
        assert_eq!(table.resolved(TileId::new(2, 4, 3)), Some((0, 7)));
        assert_eq!(table.resolved(TileId::new(1, 2, 1)), Some((0, 7)));
        table.set(TileId::new(0, 1, 0), None);
        assert_eq!(table.resolved(TileId::new(2, 4, 3)), None);
        assert_eq!(table.resolved(leaf), Some((2, 3)));
        assert_eq!(table.page(leaf), Some(3));
        assert_eq!(table.level_entries(0), [NO_PAGE, NO_PAGE]);
    }

    #[test]
    fn entries_pack_level_and_page() {
        assert_eq!(decode(encode(3, 1234)), Some((3, 1234)));
        assert_eq!(decode(NO_PAGE), None);
    }
}
