use zenith_core::quality::Quality;

use crate::render::{
    FLAG_AIRGLOW, FLAG_CLOUD_RELIEF, FLAG_CLOUDS, FLAG_MILKY_WAY, FLAG_SPACE, FLAG_TILES,
};

pub const NIGHT_HALO: [f32; 3] = [1.0, 0.0, 0.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    pub flags: u32,
    pub render_percent: u32,
}

const RICH: u32 = FLAG_CLOUD_RELIEF | FLAG_MILKY_WAY | FLAG_AIRGLOW;

pub const fn level(quality: Quality) -> Level {
    match quality {
        Quality::Full => Level {
            flags: RICH,
            render_percent: 100,
        },
        Quality::High => Level {
            flags: RICH,
            render_percent: 85,
        },
        Quality::Medium => Level {
            flags: RICH,
            render_percent: 75,
        },
        Quality::Low => Level {
            flags: RICH,
            render_percent: 65,
        },
        Quality::Minimum => Level {
            flags: FLAG_AIRGLOW,
            render_percent: 50,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub sun_intensity: f32,
    pub sun_disc: f32,
    pub relief: f32,
    pub wind: f32,
    pub shallow: f32,
    pub cities: f32,
    pub night_ambient: f32,
    pub cloud_fade: f32,
    pub tiles: bool,
    pub space: bool,
    pub halo: [f32; 3],
    pub cloud_opacity: f32,
    pub cloud_altitude: f32,
    pub cloud_shadow: f32,
    pub stars: f32,
    pub milky_way: f32,
    pub airglow: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            sun_intensity: 1.0,
            sun_disc: 1.0,
            relief: 1.0,
            wind: 3.5,
            shallow: 1.0,
            cities: 0.04,
            night_ambient: 0.0006,
            cloud_fade: 1.0,
            tiles: false,
            space: true,
            halo: NIGHT_HALO,
            cloud_opacity: 1.3,
            cloud_altitude: 7.0,
            cloud_shadow: 0.7,
            stars: 0.5,
            milky_way: 0.0014,
            airglow: 2.5e-6,
        }
    }
}

impl Look {
    pub fn glint_roughness(&self) -> f32 {
        (0.003 + 0.005_12 * self.wind.max(0.0)).sqrt()
    }

    pub fn flags(&self, level: Level) -> u32 {
        level.flags
            | if self.cloud_fade > 0.0 {
                FLAG_CLOUDS
            } else {
                0
            }
            | if self.tiles { FLAG_TILES } else { 0 }
            | if self.space { FLAG_SPACE } else { 0 }
    }
}
