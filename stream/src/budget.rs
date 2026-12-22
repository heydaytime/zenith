use zenith_core::texture::texture_bytes;
use zenith_core::wgpu;

use crate::StreamError;
use crate::pyramid::Pyramid;
use crate::table::MAX_PAGES;

pub const MIN_PAGES: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageGeometry {
    pub tile_px: u32,
    pub border: u32,
    pub mips: u32,
}

impl PageGeometry {
    pub fn new(tile_px: u32, border: u32, mips: u32) -> Result<Self, StreamError> {
        let step = 1_u32.checked_shl(mips.saturating_sub(1)).unwrap_or(0);
        if mips == 0
            || step == 0
            || !tile_px.is_multiple_of(step)
            || !border.is_multiple_of(step)
            || border < step
        {
            return Err(StreamError::Pyramid(format!(
                "tiles of {tile_px} px with a {border} px border cannot halve evenly into {mips} mips"
            )));
        }
        Ok(Self {
            tile_px,
            border,
            mips,
        })
    }

    pub fn page_px(self) -> u32 {
        self.tile_px + 2 * self.border
    }

    pub fn tile_at(self, mip: u32) -> u32 {
        self.tile_px >> mip
    }

    pub fn border_at(self, mip: u32) -> u32 {
        self.border >> mip
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BudgetPlan {
    pub budget: u64,
    pub pages: u32,
    pub page_bytes: u64,
    pub fixed_bytes: u64,
}

impl BudgetPlan {
    pub fn total(&self) -> u64 {
        self.fixed_bytes + self.page_bytes * u64::from(self.pages)
    }
}

pub struct Descriptors {
    pub base: wgpu::TextureDescriptor<'static>,
    pub scratch: wgpu::TextureDescriptor<'static>,
    pub table: wgpu::TextureDescriptor<'static>,
}

pub const UNIFORM_BYTES: u64 = 48;

fn other_view(format: wgpu::TextureFormat) -> &'static [wgpu::TextureFormat] {
    if format.has_srgb_suffix() {
        &[wgpu::TextureFormat::Rgba8Unorm]
    } else {
        &[wgpu::TextureFormat::Rgba8UnormSrgb]
    }
}

fn d2(
    label: &'static str,
    width: u32,
    height: u32,
    layers: u32,
    mips: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: layers,
        },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    }
}

pub fn base_size(pyramid: &Pyramid, geometry: PageGeometry) -> (u32, u32) {
    let tile = geometry.tile_at(geometry.mips - 1);
    (pyramid.cols(0) * tile, pyramid.rows(0) * tile)
}

pub fn pool_descriptor(
    geometry: PageGeometry,
    format: wgpu::TextureFormat,
    pages: u32,
) -> wgpu::TextureDescriptor<'static> {
    let mut pool = d2(
        "stream.pages",
        geometry.page_px(),
        geometry.page_px(),
        pages.max(1),
        geometry.mips,
        format,
        wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
    );
    pool.view_formats = other_view(format);
    pool
}

pub fn descriptors(
    pyramid: &Pyramid,
    geometry: PageGeometry,
    format: wgpu::TextureFormat,
) -> Descriptors {
    let sampled = wgpu::TextureUsages::TEXTURE_BINDING;
    let copy = wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC;
    let render = wgpu::TextureUsages::RENDER_ATTACHMENT;
    let (base_width, base_height) = base_size(pyramid, geometry);
    let base = d2(
        "stream.base",
        base_width,
        base_height,
        1,
        zenith_core::texture::full_mip_count(base_width, base_height),
        format,
        sampled | copy | render,
    );
    let scratch = d2(
        "stream.scratch",
        geometry.tile_px,
        geometry.tile_px,
        1,
        1,
        wgpu::TextureFormat::Rgba8Unorm,
        sampled | wgpu::TextureUsages::COPY_DST,
    );
    let finest = pyramid.finest();
    let table = d2(
        "stream.table",
        pyramid.cols(finest),
        pyramid.rows(finest),
        1,
        pyramid.levels(),
        wgpu::TextureFormat::R32Uint,
        sampled | wgpu::TextureUsages::COPY_DST,
    );
    Descriptors {
        base,
        scratch,
        table,
    }
}

pub fn plan(
    pyramid: &Pyramid,
    geometry: PageGeometry,
    format: wgpu::TextureFormat,
    budget: u64,
    max_layers: u32,
) -> Result<BudgetPlan, StreamError> {
    let fixed = descriptors(pyramid, geometry, format);
    let page_bytes = texture_bytes(&pool_descriptor(geometry, format, 1));
    let fixed_bytes = texture_bytes(&fixed.base)
        + texture_bytes(&fixed.scratch)
        + texture_bytes(&fixed.table)
        + UNIFORM_BYTES;
    let fitting = budget.saturating_sub(fixed_bytes) / page_bytes;
    let pages = fitting.min(u64::from(max_layers.min(MAX_PAGES))) as u32;
    if pages < MIN_PAGES {
        return Err(StreamError::BudgetTooSmall {
            budget,
            needed: fixed_bytes + page_bytes * u64::from(MIN_PAGES),
        });
    }
    Ok(BudgetPlan {
        budget,
        pages,
        page_bytes,
        fixed_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn earth() -> (Pyramid, PageGeometry) {
        (
            Pyramid::earth("t").unwrap(),
            PageGeometry::new(900, 4, 3).unwrap(),
        )
    }

    #[test]
    fn geometry_halves_evenly() {
        let geometry = PageGeometry::new(900, 4, 3).unwrap();
        assert_eq!(geometry.page_px(), 908);
        assert_eq!((geometry.tile_at(2), geometry.border_at(2)), (225, 1));
        assert!(PageGeometry::new(900, 4, 4).is_err());
        assert!(PageGeometry::new(900, 2, 3).is_err());
        assert!(PageGeometry::new(900, 0, 1).is_err());
        assert!(PageGeometry::new(900, 1, 1).is_ok());
    }

    #[test]
    fn pages_fill_the_budget_and_never_pass_it() {
        let (pyramid, geometry) = earth();
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let page = (908 * 908 + 454 * 454 + 227 * 227) * 4;
        for megabytes in [64_u64, 100, 256, 1024] {
            let budget = megabytes << 20;
            let plan = plan(&pyramid, geometry, format, budget, 2048).unwrap();
            assert_eq!(plan.page_bytes, page);
            assert!(plan.total() <= budget);
            assert!(plan.total() + plan.page_bytes > budget);
            let made = descriptors(&pyramid, geometry, format);
            let tracked = texture_bytes(&pool_descriptor(geometry, format, plan.pages))
                + texture_bytes(&made.base)
                + texture_bytes(&made.scratch)
                + texture_bytes(&made.table)
                + UNIFORM_BYTES;
            assert_eq!(tracked, plan.total());
        }
        assert_eq!(
            plan(&pyramid, geometry, format, 1 << 40, 256)
                .unwrap()
                .pages,
            256
        );
        let small = plan(&pyramid, geometry, format, 32 << 20, 2048);
        assert!(matches!(small, Err(StreamError::BudgetTooSmall { .. })));
    }
}
