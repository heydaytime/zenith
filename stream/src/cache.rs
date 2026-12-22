use crate::pyramid::{Pyramid, TileId};
use crate::table::PageTable;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadStatus {
    Waiting,
    Started,
    Ready,
    Failed,
    Fatal,
}

pub trait TileLoader {
    type Handle: Copy + PartialEq + std::fmt::Debug;

    fn start(&mut self, tile: TileId, page: u32, rank: i32) -> Self::Handle;

    fn status(&self, handle: Self::Handle) -> LoadStatus;

    fn set_rank(&mut self, handle: Self::Handle, rank: i32);

    fn cancel(&mut self, handle: Self::Handle) -> bool;

    fn release(&mut self, handle: Self::Handle);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheLimits {
    pub max_starts_per_frame: u32,
    pub max_in_flight: u32,
    pub stale_frames: u64,
    pub retry_updates: u64,
    pub max_attempts: u8,
}

impl Default for CacheLimits {
    fn default() -> Self {
        Self {
            max_starts_per_frame: 8,
            max_in_flight: 12,
            stale_frames: 30,
            retry_updates: 30,
            max_attempts: 5,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub pages: u32,
    pub resident: u32,
    pub loading: u32,
    pub retrying: u32,
    pub wanted: u32,
    pub started: u64,
    pub loaded: u64,
    pub evicted: u64,
    pub cancelled: u64,
    pub failed: u64,
    pub lost: u32,
    pub lost_coarse: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub tile: TileId,
    pub page: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum TileState<H> {
    Absent,
    Loading { page: u32, handle: H },
    Resident { page: u32 },
    Retrying { at: u64 },
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TileSlot<H> {
    state: TileState<H>,
    wanted: u64,
    priority: f32,
    failures: u8,
}

const NO_TILE: u32 = u32::MAX;
const BACKGROUND: f32 = -1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PageSlot {
    tile: u32,
    used: u64,
    loading: bool,
}

#[derive(Debug)]
pub struct Cache<H> {
    pyramid: Pyramid,
    limits: CacheLimits,
    tiles: Vec<TileSlot<H>>,
    pages: Vec<PageSlot>,
    free: Vec<u32>,
    table: PageTable,
    frame: u64,
    updates: u64,
    wanted: Vec<u32>,
    candidates: Vec<u32>,
    in_flight: Vec<u32>,
    retrying: u32,
    arrived: Vec<Arrival>,
    stats: CacheStats,
}

impl<H: Copy + PartialEq + std::fmt::Debug> Cache<H> {
    pub fn new(pyramid: &Pyramid, pages: u32, limits: CacheLimits) -> Self {
        let count = pyramid.tile_count() as usize;
        Self {
            pyramid: pyramid.clone(),
            limits,
            tiles: vec![
                TileSlot {
                    state: TileState::Absent,
                    wanted: 0,
                    priority: 0.0,
                    failures: 0,
                };
                count
            ],
            pages: vec![
                PageSlot {
                    tile: NO_TILE,
                    used: 0,
                    loading: false,
                };
                pages as usize
            ],
            free: (0..pages).rev().collect(),
            table: PageTable::new(pyramid),
            frame: 1,
            updates: 0,
            wanted: Vec::with_capacity(count),
            candidates: Vec::with_capacity(count),
            in_flight: Vec::with_capacity(limits.max_in_flight as usize),
            retrying: 0,
            arrived: Vec::with_capacity(limits.max_in_flight as usize),
            stats: CacheStats {
                pages,
                ..CacheStats::default()
            },
        }
    }

    pub fn pyramid(&self) -> &Pyramid {
        &self.pyramid
    }

    pub fn table(&self) -> &PageTable {
        &self.table
    }

    pub fn table_mut(&mut self) -> &mut PageTable {
        &mut self.table
    }

    pub fn arrived(&self) -> &[Arrival] {
        &self.arrived
    }

    pub fn frame(&self) -> u64 {
        self.frame
    }

    pub fn stats(&self) -> CacheStats {
        CacheStats {
            loading: self.in_flight.len() as u32,
            retrying: self.retrying,
            wanted: self.wanted.len() as u32,
            ..self.stats
        }
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
        self.wanted.clear();
    }

    pub fn is_wanted(&self, tile: TileId) -> bool {
        self.tiles[self.pyramid.index(tile) as usize].wanted == self.frame
    }

    pub fn is_lost(&self, tile: TileId) -> bool {
        matches!(
            self.tiles[self.pyramid.index(tile) as usize].state,
            TileState::Lost
        )
    }

    pub fn want(&mut self, tile: TileId, priority: f32) {
        self.mark(tile, priority.clamp(0.0, 1.0));
    }

    pub fn want_background(&mut self, tile: TileId) {
        self.mark(tile, BACKGROUND);
    }

    fn mark(&mut self, tile: TileId, priority: f32) {
        let mut current = Some(tile);
        while let Some(tile) = current {
            let index = self.pyramid.index(tile);
            let slot = &mut self.tiles[index as usize];
            if slot.wanted == self.frame {
                if priority <= slot.priority {
                    return;
                }
                slot.priority = priority;
            } else {
                slot.wanted = self.frame;
                slot.priority = priority;
                self.wanted.push(index);
                if let TileState::Resident { page } = slot.state {
                    self.pages[page as usize].used = self.frame;
                }
            }
            current = tile.parent();
        }
    }

    fn rank(&self, index: u32) -> i32 {
        let priority = self.tiles[index as usize].priority;
        if priority < 0.0 {
            return 0;
        }
        let tile = self.pyramid.tile(index);
        let coarse = (self.pyramid.levels() - tile.level) as i32;
        (coarse << 16) | (priority * f32::from(1_u16 << 15)) as i32
    }

    fn free_page(&mut self, page: u32) {
        self.pages[page as usize] = PageSlot {
            tile: NO_TILE,
            used: 0,
            loading: false,
        };
        self.free.push(page);
    }

    pub fn update<L: TileLoader<Handle = H>>(&mut self, loader: &mut L) -> Result<(), (TileId, H)> {
        self.arrived.clear();
        self.updates += 1;
        self.poll_in_flight(loader)?;
        self.start_loads(loader);
        Ok(())
    }

    fn poll_in_flight<L: TileLoader<Handle = H>>(
        &mut self,
        loader: &mut L,
    ) -> Result<(), (TileId, H)> {
        let mut cursor = 0;
        while cursor < self.in_flight.len() {
            let index = self.in_flight[cursor];
            let slot = self.tiles[index as usize];
            let TileState::Loading { page, handle } = slot.state else {
                self.in_flight.swap_remove(cursor);
                continue;
            };
            let tile = self.pyramid.tile(index);
            let wanted_now = slot.wanted == self.frame;
            let abandon = match loader.status(handle) {
                LoadStatus::Ready => {
                    loader.release(handle);
                    self.tiles[index as usize].state = TileState::Resident { page };
                    self.tiles[index as usize].failures = 0;
                    self.pages[page as usize] = PageSlot {
                        tile: index,
                        used: slot.wanted,
                        loading: false,
                    };
                    self.table.set(tile, Some(page));
                    self.arrived.push(Arrival { tile, page });
                    self.stats.loaded += 1;
                    self.stats.resident += 1;
                    self.in_flight.swap_remove(cursor);
                    continue;
                }
                LoadStatus::Fatal => return Err((tile, handle)),
                LoadStatus::Failed => {
                    loader.release(handle);
                    self.free_page(page);
                    self.fail(index);
                    self.in_flight.swap_remove(cursor);
                    continue;
                }
                LoadStatus::Waiting if wanted_now => {
                    loader.set_rank(handle, self.rank(index));
                    false
                }
                LoadStatus::Waiting => loader.cancel(handle),
                LoadStatus::Started => {
                    self.frame.saturating_sub(slot.wanted) > self.limits.stale_frames
                }
            };
            if abandon {
                loader.release(handle);
                self.tiles[index as usize].state = TileState::Absent;
                self.free_page(page);
                self.stats.cancelled += 1;
                self.in_flight.swap_remove(cursor);
            } else {
                cursor += 1;
            }
        }
        Ok(())
    }

    fn fail(&mut self, index: u32) {
        let slot = &mut self.tiles[index as usize];
        slot.failures = slot.failures.saturating_add(1);
        self.stats.failed += 1;
        slot.state = if slot.failures >= self.limits.max_attempts {
            self.stats.lost += 1;
            if self.pyramid.tile(index).level == 0 {
                self.stats.lost_coarse += 1;
            }
            TileState::Lost
        } else {
            TileState::Retrying {
                at: self.updates.saturating_add(
                    self.limits
                        .retry_updates
                        .saturating_mul(1 << u32::from(slot.failures - 1).min(63)),
                ),
            }
        };
    }

    fn start_loads<L: TileLoader<Handle = H>>(&mut self, loader: &mut L) {
        let mut candidates = std::mem::take(&mut self.candidates);
        candidates.clear();
        let updates = self.updates;
        let mut retrying = 0;
        candidates.extend(self.wanted.iter().copied().filter(|index| {
            match self.tiles[*index as usize].state {
                TileState::Absent => true,
                TileState::Retrying { at } => {
                    retrying += 1;
                    at <= updates
                }
                TileState::Loading { .. } | TileState::Resident { .. } | TileState::Lost => false,
            }
        }));
        self.retrying = retrying;
        let levels = &self.pyramid;
        let tiles = &self.tiles;
        candidates.sort_unstable_by(|a, b| {
            let (slot_a, slot_b) = (&tiles[*a as usize], &tiles[*b as usize]);
            (slot_a.priority < 0.0)
                .cmp(&(slot_b.priority < 0.0))
                .then(levels.tile(*a).level.cmp(&levels.tile(*b).level))
                .then(slot_b.priority.total_cmp(&slot_a.priority))
                .then(a.cmp(b))
        });
        for (started, &index) in candidates.iter().enumerate() {
            if started >= self.limits.max_starts_per_frame as usize
                || self.in_flight.len() >= self.limits.max_in_flight as usize
            {
                break;
            }
            let Some(page) = self.claim_page() else {
                break;
            };
            let tile = self.pyramid.tile(index);
            let handle = loader.start(tile, page, self.rank(index));
            self.tiles[index as usize].state = TileState::Loading { page, handle };
            self.pages[page as usize] = PageSlot {
                tile: index,
                used: self.frame,
                loading: true,
            };
            self.in_flight.push(index);
            self.stats.started += 1;
        }
        self.candidates = candidates;
    }

    fn claim_page(&mut self) -> Option<u32> {
        if let Some(page) = self.free.pop() {
            return Some(page);
        }
        let mut oldest: Option<(u32, u64)> = None;
        for (page, slot) in self.pages.iter().enumerate() {
            if slot.loading || slot.tile == NO_TILE || slot.used >= self.frame {
                continue;
            }
            if oldest.is_none_or(|(_, used)| slot.used < used) {
                oldest = Some((page as u32, slot.used));
            }
        }
        let (page, _) = oldest?;
        let index = self.pages[page as usize].tile;
        self.tiles[index as usize].state = TileState::Absent;
        self.table.set(self.pyramid.tile(index), None);
        self.stats.evicted += 1;
        self.stats.resident -= 1;
        Some(page)
    }

    pub fn reset_pages(&mut self, pages: u32, mut release: impl FnMut(H)) {
        for index in self.in_flight.drain(..) {
            if let TileState::Loading { handle, .. } = self.tiles[index as usize].state {
                release(handle);
            }
        }
        for slot in &mut self.tiles {
            if matches!(
                slot.state,
                TileState::Loading { .. } | TileState::Resident { .. }
            ) {
                slot.state = TileState::Absent;
            }
        }
        self.pages.clear();
        self.pages.resize(
            pages as usize,
            PageSlot {
                tile: NO_TILE,
                used: 0,
                loading: false,
            },
        );
        self.free.clear();
        self.free.extend((0..pages).rev());
        self.table = PageTable::new(&self.pyramid);
        self.arrived.clear();
        self.stats.pages = pages;
        self.stats.resident = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Default)]
    struct Fake {
        next: u32,
        loads: Vec<(TileId, u32, i32, LoadStatus)>,
        released: Vec<u32>,
    }

    impl Fake {
        fn finish_all(&mut self) {
            for load in &mut self.loads {
                if matches!(load.3, LoadStatus::Waiting | LoadStatus::Started) {
                    load.3 = LoadStatus::Ready;
                }
            }
        }

        fn started(&self) -> Vec<TileId> {
            self.loads.iter().map(|load| load.0).collect()
        }
    }

    impl TileLoader for Fake {
        type Handle = u32;

        fn start(&mut self, tile: TileId, page: u32, rank: i32) -> u32 {
            self.next += 1;
            self.loads.push((tile, page, rank, LoadStatus::Waiting));
            self.next - 1
        }

        fn status(&self, handle: u32) -> LoadStatus {
            self.loads[handle as usize].3
        }

        fn set_rank(&mut self, handle: u32, rank: i32) {
            self.loads[handle as usize].2 = rank;
        }

        fn cancel(&mut self, handle: u32) -> bool {
            let load = &mut self.loads[handle as usize];
            if load.3 == LoadStatus::Waiting {
                load.3 = LoadStatus::Failed;
                true
            } else {
                false
            }
        }

        fn release(&mut self, handle: u32) {
            self.released.push(handle);
        }
    }

    fn pyramid() -> Pyramid {
        Pyramid::new(3, 2, 1, 4, true, "t", "png").unwrap()
    }

    fn limits() -> CacheLimits {
        CacheLimits {
            max_starts_per_frame: 8,
            max_in_flight: 8,
            stale_frames: 2,
            ..CacheLimits::default()
        }
    }

    #[test]
    fn coarse_levels_load_first_then_priority() {
        let mut cache = Cache::new(&pyramid(), 16, limits());
        let mut loader = Fake::default();
        cache.begin_frame();
        cache.want(TileId::new(2, 0, 0), 0.2);
        cache.want(TileId::new(2, 7, 3), 0.9);
        cache.update(&mut loader).unwrap();
        assert_eq!(
            loader.started(),
            [
                TileId::new(0, 1, 0),
                TileId::new(0, 0, 0),
                TileId::new(1, 3, 1),
                TileId::new(1, 0, 0),
                TileId::new(2, 7, 3),
                TileId::new(2, 0, 0),
            ]
        );
        assert!(loader.loads[0].2 > loader.loads[2].2);
        assert!(loader.loads[4].2 > loader.loads[5].2);
        loader.finish_all();
        cache.begin_frame();
        cache.want(TileId::new(2, 7, 3), 0.9);
        cache.update(&mut loader).unwrap();
        assert_eq!(cache.arrived().len(), 6);
        assert_eq!(cache.table().resolved(TileId::new(2, 7, 3)), Some((2, 4)));
        assert_eq!(cache.table().resolved(TileId::new(2, 1, 0)), Some((1, 3)));
        let stats = cache.stats();
        assert_eq!((stats.resident, stats.loading, stats.loaded), (6, 0, 6));
    }

    #[test]
    fn background_tiles_load_after_every_wanted_tile_at_the_lowest_rank() {
        let mut cache = Cache::new(&pyramid(), 16, limits());
        let mut loader = Fake::default();
        cache.begin_frame();
        cache.want_background(TileId::new(0, 0, 0));
        cache.want_background(TileId::new(0, 1, 0));
        cache.want(TileId::new(1, 3, 1), 0.4);
        cache.want_background(TileId::new(1, 3, 1));
        cache.update(&mut loader).unwrap();
        assert_eq!(
            loader.started(),
            [
                TileId::new(0, 1, 0),
                TileId::new(1, 3, 1),
                TileId::new(0, 0, 0),
            ]
        );
        assert_eq!(loader.loads[2].2, 0);
        assert!(loader.loads[1].2 > 0);
    }

    #[test]
    fn resetting_the_pages_releases_loads_and_keeps_the_frames_wants() {
        let mut cache = Cache::new(&pyramid(), 8, limits());
        let mut loader = Fake::default();
        cache.begin_frame();
        cache.want(TileId::new(0, 0, 0), 0.5);
        cache.want(TileId::new(0, 1, 0), 0.5);
        cache.update(&mut loader).unwrap();
        loader.loads[0].3 = LoadStatus::Ready;
        cache.begin_frame();
        cache.want(TileId::new(0, 0, 0), 0.5);
        cache.want(TileId::new(0, 1, 0), 0.5);
        cache.update(&mut loader).unwrap();
        assert_eq!(cache.stats().resident, 1);
        cache.begin_frame();
        cache.want(TileId::new(0, 0, 0), 0.5);
        let mut released = Vec::new();
        cache.reset_pages(3, |handle| released.push(handle));
        assert_eq!(released, [1]);
        assert_eq!(cache.table().resolved(TileId::new(0, 0, 0)), None);
        let stats = cache.stats();
        assert_eq!((stats.pages, stats.resident, stats.loading), (3, 0, 0));
        cache.update(&mut loader).unwrap();
        assert_eq!(loader.started()[2..], [TileId::new(0, 0, 0)]);
    }

    #[test]
    fn full_pools_evict_least_recently_used_pages_never_wanted_ones() {
        let mut cache = Cache::new(&pyramid(), 3, limits());
        let mut loader = Fake::default();
        cache.begin_frame();
        cache.want(TileId::new(2, 0, 0), 0.5);
        cache.update(&mut loader).unwrap();
        loader.finish_all();
        cache.begin_frame();
        cache.want(TileId::new(2, 0, 0), 0.5);
        cache.update(&mut loader).unwrap();
        assert_eq!(cache.stats().resident, 3);
        cache.begin_frame();
        cache.want(TileId::new(1, 0, 0), 0.5);
        cache.update(&mut loader).unwrap();
        cache.begin_frame();
        cache.want(TileId::new(2, 7, 3), 0.5);
        cache.want(TileId::new(1, 0, 0), 0.5);
        cache.update(&mut loader).unwrap();
        assert_eq!(loader.started()[3], TileId::new(0, 1, 0));
        assert_eq!(loader.started().len(), 4);
        assert_eq!(cache.table().page(TileId::new(2, 0, 0)), None);
        assert_eq!(cache.table().resolved(TileId::new(2, 0, 0)), Some((1, 1)));
        assert_eq!(cache.stats().evicted, 1);
        cache.begin_frame();
        cache.want(TileId::new(2, 7, 3), 0.5);
        cache.want(TileId::new(1, 0, 0), 0.5);
        cache.update(&mut loader).unwrap();
        assert_eq!(loader.started().len(), 4);
    }

    #[test]
    fn stale_requests_are_cancelled_before_they_start() {
        let mut cache = Cache::new(&pyramid(), 8, limits());
        let mut loader = Fake::default();
        cache.begin_frame();
        cache.want(TileId::new(0, 0, 0), 0.5);
        cache.want(TileId::new(0, 1, 0), 0.5);
        cache.update(&mut loader).unwrap();
        loader.loads[1].3 = LoadStatus::Started;
        cache.begin_frame();
        cache.update(&mut loader).unwrap();
        assert_eq!(loader.released, [0]);
        assert_eq!(cache.stats().cancelled, 1);
        assert_eq!(cache.stats().loading, 1);
        for _ in 0..3 {
            cache.begin_frame();
            cache.update(&mut loader).unwrap();
        }
        assert_eq!(loader.released, [0, 1]);
        assert_eq!(cache.stats().loading, 0);
    }

    #[test]
    fn failed_tiles_retry_with_backoff_then_are_lost_for_good() {
        let mut cache = Cache::new(
            &pyramid(),
            1,
            CacheLimits {
                retry_updates: 2,
                max_attempts: 3,
                ..limits()
            },
        );
        let mut loader = Fake::default();
        let tile = TileId::new(0, 0, 0);
        let step = |cache: &mut Cache<u32>, loader: &mut Fake| {
            cache.begin_frame();
            cache.want(tile, 0.5);
            cache.update(loader).unwrap();
        };
        let mut started_at = Vec::new();
        for update in 1..=20 {
            let before = loader.loads.len();
            step(&mut cache, &mut loader);
            if loader.loads.len() > before {
                started_at.push(update);
            }
            if let Some(load) = loader.loads.last_mut()
                && load.3 == LoadStatus::Waiting
            {
                load.3 = LoadStatus::Failed;
            }
        }
        assert_eq!(started_at, [1, 4, 9]);
        assert_eq!(loader.released, [0, 1, 2]);
        assert!(cache.is_lost(tile));
        assert_eq!(cache.table().resolved(tile), None);
        let stats = cache.stats();
        assert_eq!(
            (
                stats.failed,
                stats.lost,
                stats.lost_coarse,
                stats.loading,
                stats.resident
            ),
            (3, 1, 1, 0, 0)
        );
        cache.reset_pages(1, |_| {});
        cache.begin_frame();
        cache.want(tile, 0.5);
        cache.want(TileId::new(0, 1, 0), 0.5);
        cache.update(&mut loader).unwrap();
        assert!(cache.is_lost(tile));
        assert_eq!(loader.started()[3..], [TileId::new(0, 1, 0)]);
    }

    #[test]
    fn a_tile_that_loads_after_failing_starts_its_backoff_afresh() {
        let mut cache = Cache::new(
            &pyramid(),
            4,
            CacheLimits {
                retry_updates: 1,
                max_attempts: 2,
                ..limits()
            },
        );
        let mut loader = Fake::default();
        let tile = TileId::new(0, 1, 0);
        for status in [LoadStatus::Failed, LoadStatus::Ready] {
            for _ in 0..2 {
                cache.begin_frame();
                cache.want(tile, 0.5);
                cache.update(&mut loader).unwrap();
            }
            if let Some(load) = loader.loads.last_mut() {
                load.3 = status;
            }
        }
        cache.begin_frame();
        cache.want(tile, 0.5);
        cache.update(&mut loader).unwrap();
        assert_eq!(cache.table().resolved(tile), Some((0, 0)));
        assert_eq!(cache.tiles[cache.pyramid.index(tile) as usize].failures, 0);
        assert_eq!((cache.stats().failed, cache.stats().lost), (1, 0));
    }

    #[test]
    fn a_late_tile_lands_however_long_it_takes_while_wanted() {
        let mut cache = Cache::new(&pyramid(), 4, limits());
        let mut loader = Fake::default();
        let tile = TileId::new(0, 0, 0);
        cache.begin_frame();
        cache.want(tile, 0.5);
        cache.update(&mut loader).unwrap();
        loader.loads[0].3 = LoadStatus::Started;
        for _ in 0..240 {
            cache.begin_frame();
            cache.want(tile, 0.5);
            cache.update(&mut loader).unwrap();
        }
        assert_eq!(cache.stats().loading, 1);
        loader.loads[0].3 = LoadStatus::Ready;
        cache.begin_frame();
        cache.want(tile, 0.5);
        cache.update(&mut loader).unwrap();
        assert_eq!(cache.arrived(), [Arrival { tile, page: 0 }]);
        assert_eq!(loader.loads.len(), 1);
        assert_eq!(cache.stats().failed, 0);
    }

    #[test]
    fn a_fatal_load_stops_the_cache() {
        let mut cache = Cache::new(&pyramid(), 4, limits());
        let mut loader = Fake::default();
        cache.begin_frame();
        cache.want(TileId::new(0, 0, 0), 0.5);
        cache.update(&mut loader).unwrap();
        loader.loads[0].3 = LoadStatus::Fatal;
        cache.begin_frame();
        cache.want(TileId::new(0, 0, 0), 0.5);
        assert_eq!(cache.update(&mut loader), Err((TileId::new(0, 0, 0), 0)));
    }

    #[test]
    fn work_per_frame_is_bounded() {
        let mut cache = Cache::new(
            &pyramid(),
            40,
            CacheLimits {
                max_starts_per_frame: 3,
                max_in_flight: 5,
                stale_frames: 2,
                ..CacheLimits::default()
            },
        );
        let mut loader = Fake::default();
        for _ in 0..2 {
            cache.begin_frame();
            for x in 0..8 {
                cache.want(TileId::new(2, x, 2), 0.5);
            }
            cache.update(&mut loader).unwrap();
        }
        assert_eq!(loader.loads.len(), 5);
        assert_eq!(cache.stats().loading, 5);
    }
}
