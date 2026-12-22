use crate::StreamError;

pub const MAX_LEVELS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileId {
    pub level: u32,
    pub x: u32,
    pub y: u32,
}

impl TileId {
    pub const fn new(level: u32, x: u32, y: u32) -> Self {
        Self { level, x, y }
    }

    pub const fn parent(self) -> Option<Self> {
        if self.level == 0 {
            None
        } else {
            Some(Self::new(self.level - 1, self.x / 2, self.y / 2))
        }
    }

    #[must_use]
    pub const fn ancestor(self, level: u32) -> Self {
        let shift = self.level - level;
        Self::new(level, self.x >> shift, self.y >> shift)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pyramid {
    levels: u32,
    coarse_cols: u32,
    coarse_rows: u32,
    tile_px: u32,
    wrap_x: bool,
    root: String,
    extension: String,
    offsets: [u32; MAX_LEVELS + 1],
}

impl Pyramid {
    pub fn new(
        levels: u32,
        coarse_cols: u32,
        coarse_rows: u32,
        tile_px: u32,
        wrap_x: bool,
        root: &str,
        extension: &str,
    ) -> Result<Self, StreamError> {
        if levels == 0 || levels as usize > MAX_LEVELS {
            return Err(StreamError::Pyramid(format!(
                "{levels} levels is outside 1..={MAX_LEVELS}"
            )));
        }
        if coarse_cols == 0 || coarse_rows == 0 || tile_px == 0 {
            return Err(StreamError::Pyramid(
                "the coarsest level and the tile size must be non-empty".to_owned(),
            ));
        }
        let mut offsets = [0; MAX_LEVELS + 1];
        for level in 0..levels as usize {
            let cols = u64::from(coarse_cols) << level;
            let rows = u64::from(coarse_rows) << level;
            let next = u64::from(offsets[level]) + cols * rows;
            offsets[level + 1] = u32::try_from(next).map_err(|_| {
                StreamError::Pyramid(format!("{next} tiles do not fit a 32-bit index"))
            })?;
        }
        Ok(Self {
            levels,
            coarse_cols,
            coarse_rows,
            tile_px,
            wrap_x,
            root: root.trim_end_matches('/').to_owned(),
            extension: extension.to_owned(),
            offsets,
        })
    }

    pub fn earth(root: &str) -> Result<Self, StreamError> {
        Self::new(4, 12, 6, 900, true, root, "webp")
    }

    pub fn levels(&self) -> u32 {
        self.levels
    }

    pub fn tile_px(&self) -> u32 {
        self.tile_px
    }

    pub fn wraps_x(&self) -> bool {
        self.wrap_x
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    pub fn extension(&self) -> &str {
        &self.extension
    }

    #[must_use]
    pub fn with_source(&self, root: &str, extension: &str) -> Self {
        Self {
            root: root.trim_end_matches('/').to_owned(),
            extension: extension.to_owned(),
            ..self.clone()
        }
    }

    pub fn cols(&self, level: u32) -> u32 {
        self.coarse_cols << level
    }

    pub fn rows(&self, level: u32) -> u32 {
        self.coarse_rows << level
    }

    pub fn finest(&self) -> u32 {
        self.levels - 1
    }

    pub fn level_width(&self, level: u32) -> u32 {
        self.cols(level) * self.tile_px
    }

    pub fn level_height(&self, level: u32) -> u32 {
        self.rows(level) * self.tile_px
    }

    pub fn tile_count(&self) -> u32 {
        self.offsets[self.levels as usize]
    }

    pub fn level_range(&self, level: u32) -> std::ops::Range<u32> {
        self.offsets[level as usize]..self.offsets[level as usize + 1]
    }

    pub fn contains(&self, tile: TileId) -> bool {
        tile.level < self.levels && tile.x < self.cols(tile.level) && tile.y < self.rows(tile.level)
    }

    pub fn index(&self, tile: TileId) -> u32 {
        self.offsets[tile.level as usize] + tile.y * self.cols(tile.level) + tile.x
    }

    pub fn tile(&self, index: u32) -> TileId {
        let level = self.offsets[1..=self.levels as usize]
            .iter()
            .position(|end| index < *end)
            .unwrap_or(self.levels as usize - 1) as u32;
        let local = index - self.offsets[level as usize];
        let cols = self.cols(level);
        TileId::new(level, local % cols, local / cols)
    }

    pub fn neighbor(&self, tile: TileId, dx: i32, dy: i32) -> Option<TileId> {
        let cols = i64::from(self.cols(tile.level));
        let rows = i64::from(self.rows(tile.level));
        let y = i64::from(tile.y) + i64::from(dy);
        if !(0..rows).contains(&y) {
            return None;
        }
        let x = i64::from(tile.x) + i64::from(dx);
        let x = if self.wrap_x {
            x.rem_euclid(cols)
        } else if (0..cols).contains(&x) {
            x
        } else {
            return None;
        };
        Some(TileId::new(tile.level, x as u32, y as u32))
    }

    pub fn path(&self, tile: TileId) -> String {
        format!(
            "{}/{}/{}-{}.{}",
            self.root,
            self.level_width(tile.level),
            tile.y,
            tile.x,
            self.extension
        )
    }

    pub fn level_for_density(&self, finest_texels_per_pixel: f32) -> u32 {
        let lod = finest_texels_per_pixel.max(1.0).log2().floor();
        let coarser = (lod as u32).min(self.finest());
        self.finest() - coarser
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn earth() -> Pyramid {
        Pyramid::earth("tiles").unwrap()
    }

    #[test]
    fn indices_are_dense_and_invertible() {
        let pyramid = earth();
        assert_eq!(pyramid.tile_count(), 72 + 288 + 1152 + 4608);
        for index in [0, 71, 72, 359, 360, 6119] {
            assert_eq!(pyramid.index(pyramid.tile(index)), index);
        }
        assert_eq!(pyramid.tile(72), TileId::new(1, 0, 0));
        assert_eq!(pyramid.tile(6119), TileId::new(3, 95, 47));
    }

    #[test]
    fn neighbors_wrap_in_longitude_and_stop_at_the_poles() {
        let pyramid = earth();
        let edge = TileId::new(0, 11, 0);
        assert_eq!(pyramid.neighbor(edge, 1, 0), Some(TileId::new(0, 0, 0)));
        assert_eq!(pyramid.neighbor(edge, 0, -1), None);
        assert_eq!(
            pyramid.neighbor(TileId::new(0, 0, 5), -1, 0),
            Some(TileId::new(0, 11, 5))
        );
    }

    #[test]
    fn paths_follow_the_site_naming() {
        let pyramid = earth();
        assert_eq!(pyramid.path(TileId::new(2, 7, 3)), "tiles/43200/3-7.webp");
        assert_eq!(TileId::new(3, 9, 5).ancestor(1), TileId::new(1, 2, 1));
    }

    #[test]
    fn density_picks_the_coarsest_level_at_or_above_screen_resolution() {
        let pyramid = earth();
        assert_eq!(pyramid.level_for_density(0.25), 3);
        assert_eq!(pyramid.level_for_density(1.9), 3);
        assert_eq!(pyramid.level_for_density(2.0), 2);
        assert_eq!(pyramid.level_for_density(7.9), 1);
        assert_eq!(pyramid.level_for_density(400.0), 0);
    }
}
