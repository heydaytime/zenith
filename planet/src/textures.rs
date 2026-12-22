use zenith_core::ZenithError;
use zenith_core::assets::{
    AssetServer, ColorSpace, Fallback, LoadState, TextureHandle, TextureOptions,
};
use zenith_core::wgpu;

macro_rules! earth {
    ($file:literal) => {
        concat!("cache/earth/", $file)
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    Low,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Map {
    Day,
    Night,
    Clouds,
    Surface,
    Bathymetry,
}

const MAPS: [Map; 5] = [
    Map::Day,
    Map::Night,
    Map::Clouds,
    Map::Surface,
    Map::Bathymetry,
];

impl Map {
    const fn low(self) -> &'static str {
        match self {
            Self::Day => earth!("day-2k.jpg"),
            Self::Night => earth!("night-2k.jpg"),
            Self::Clouds => earth!("clouds-2k.jpg"),
            Self::Surface => earth!("surface-2k.png"),
            Self::Bathymetry => earth!("bathymetry-2k.png"),
        }
    }

    const fn high(self) -> Option<&'static str> {
        match self {
            Self::Day => None,
            Self::Night => Some(earth!("night-8k.jpg")),
            Self::Clouds => Some(earth!("clouds-8k.jpg")),
            Self::Surface => Some(earth!("surface-8k.png")),
            Self::Bathymetry => Some(earth!("bathymetry-8k.png")),
        }
    }

    const fn options(self) -> TextureOptions {
        let color_space = match self {
            Self::Day | Self::Night => ColorSpace::Srgb,
            Self::Clouds | Self::Surface | Self::Bathymetry => ColorSpace::Linear,
        };
        let fallback = match self {
            Self::Surface => Fallback::FlatNormal,
            Self::Day | Self::Night | Self::Clouds | Self::Bathymetry => Fallback::Black,
        };
        TextureOptions {
            color_space,
            mips: true,
            fallback,
        }
    }
}

#[derive(Debug)]
pub struct EarthViews<'a> {
    pub day: &'a wgpu::TextureView,
    pub night: &'a wgpu::TextureView,
    pub clouds: &'a wgpu::TextureView,
    pub surface: &'a wgpu::TextureView,
    pub bathymetry: &'a wgpu::TextureView,
}

#[derive(Debug)]
pub struct EarthTextures {
    low: [TextureHandle; 5],
    high: [Option<TextureHandle>; 5],
    detail: Detail,
    bound: Option<u32>,
}

impl EarthTextures {
    pub fn request(assets: &mut AssetServer, detail: Detail) -> Self {
        Self {
            low: MAPS.map(|map| assets.load_texture(map.low(), map.options())),
            high: [None; 5],
            detail,
            bound: None,
        }
    }

    pub fn set_detail(&mut self, detail: Detail) {
        self.detail = detail;
    }

    fn ready(assets: &AssetServer, handle: TextureHandle) -> Result<bool, ZenithError> {
        if let Some(error) = assets.error(handle.id()) {
            return Err(error.clone().into());
        }
        Ok(assets.texture_state(handle) == LoadState::Ready)
    }

    fn chosen(
        &self,
        assets: &AssetServer,
        index: usize,
    ) -> Result<(TextureHandle, u32), ZenithError> {
        if self.detail == Detail::High
            && let Some(high) = self.high[index]
            && Self::ready(assets, high)?
        {
            return Ok((high, 2));
        }
        let low = self.low[index];
        Ok((low, u32::from(Self::ready(assets, low)?)))
    }

    pub fn update(&mut self, assets: &mut AssetServer) -> Result<bool, ZenithError> {
        let mut signature = 0;
        let mut all_low = true;
        for index in 0..MAPS.len() {
            let (_, state) = self.chosen(assets, index)?;
            all_low &= state > 0;
            signature |= state << (index * 2);
        }
        if all_low && self.detail == Detail::High {
            for (map, high) in MAPS.iter().zip(&mut self.high) {
                if let Some(path) = map.high()
                    && high.is_none()
                {
                    *high = Some(assets.load_texture(path, map.options()));
                }
            }
        }
        let changed = self.bound != Some(signature);
        self.bound = Some(signature);
        Ok(changed)
    }

    pub fn loaded(&self, assets: &AssetServer) -> bool {
        (0..MAPS.len()).all(|index| self.chosen(assets, index).is_ok_and(|(_, state)| state > 0))
    }

    pub fn settled(&self, assets: &AssetServer) -> bool {
        MAPS.iter().enumerate().all(|(index, map)| {
            let wanted = match (self.detail, map.high()) {
                (Detail::High, Some(_)) => 2,
                _ => 1,
            };
            self.chosen(assets, index)
                .is_ok_and(|(_, state)| state == wanted)
        })
    }

    pub fn views<'a>(&self, assets: &'a AssetServer) -> Result<EarthViews<'a>, ZenithError> {
        let view = |index| {
            self.chosen(assets, index)
                .map(|(handle, _)| assets.texture(handle))
        };
        Ok(EarthViews {
            day: view(0)?,
            night: view(1)?,
            clouds: view(2)?,
            surface: view(3)?,
            bathymetry: view(4)?,
        })
    }
}
