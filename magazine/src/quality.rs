use zenith_core::quality::{Quality, Recipe};
use zenith_post::AoSettings;

use crate::mask::MaskParams;
use crate::render::Variant;

pub const TEXT_DENSITY: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ao {
    pub slices: u32,
    pub steps: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    pub search_taps: u32,
    pub filter_taps: u32,
    pub mask_step: i32,
    pub ao: Option<Ao>,
    pub reflection: bool,
    pub dof: bool,
    pub render_percent: u32,
}

pub const fn level(quality: Quality) -> Level {
    match quality {
        Quality::Full => Level {
            search_taps: 12,
            filter_taps: 16,
            mask_step: 2,
            ao: Some(Ao {
                slices: 3,
                steps: 4,
            }),
            reflection: true,
            dof: true,
            render_percent: 100,
        },
        Quality::High => Level {
            search_taps: 8,
            filter_taps: 10,
            mask_step: 2,
            ao: Some(Ao {
                slices: 2,
                steps: 4,
            }),
            reflection: true,
            dof: true,
            render_percent: 100,
        },
        Quality::Medium => Level {
            search_taps: 8,
            filter_taps: 10,
            mask_step: 4,
            ao: Some(Ao {
                slices: 2,
                steps: 3,
            }),
            reflection: false,
            dof: true,
            render_percent: 100,
        },
        Quality::Low => Level {
            search_taps: 6,
            filter_taps: 8,
            mask_step: 4,
            ao: Some(Ao {
                slices: 1,
                steps: 3,
            }),
            reflection: false,
            dof: false,
            render_percent: 85,
        },
        Quality::Minimum => Level {
            search_taps: 6,
            filter_taps: 8,
            mask_step: 4,
            ao: None,
            reflection: false,
            dof: false,
            render_percent: 75,
        },
    }
}

impl Level {
    pub const fn mask(self) -> MaskParams {
        MaskParams {
            search_taps: self.search_taps,
            filter_taps: self.filter_taps,
            step: self.mask_step,
            pad: 0,
        }
    }

    pub const fn apply(self, settings: &mut AoSettings) {
        if let Some(ao) = self.ao {
            settings.slices = ao.slices;
            settings.steps = ao.steps;
        }
    }

    pub fn variant(self, f_stop: f32) -> Variant {
        Variant {
            dof: self.dof && f_stop > 0.0,
            ao: self.ao.is_some(),
        }
    }

    pub fn recipe(self) -> Recipe {
        Recipe {
            render_scale: self.render_percent as f32 / 100.0,
            min_pixel_density: TEXT_DENSITY,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ao_cost(level: Level) -> u32 {
        level.ao.map_or(0, |ao| ao.slices * ao.steps)
    }

    #[test]
    fn each_level_costs_no_more_than_the_one_above() {
        for pair in Quality::ALL.windows(2) {
            let (below, above) = (level(pair[0]), level(pair[1]));
            assert!(
                below.search_taps <= above.search_taps && below.filter_taps <= above.filter_taps
            );
            assert!(below.mask_step >= above.mask_step);
            assert!(ao_cost(below) <= ao_cost(above));
            assert!(below.reflection <= above.reflection && below.dof <= above.dof);
            assert!(below.render_percent <= above.render_percent);
        }
    }

    #[test]
    fn resolution_drops_only_after_every_effect_has_dropped() {
        let full_resolution: Vec<Quality> = Quality::ALL
            .into_iter()
            .filter(|quality| level(*quality).render_percent == 100)
            .collect();
        assert_eq!(
            full_resolution,
            [Quality::Medium, Quality::High, Quality::Full]
        );
        let medium = level(Quality::Medium);
        let low = level(Quality::Low);
        assert!(ao_cost(low) < ao_cost(medium) && !low.dof && medium.dof);
        assert!(!medium.reflection);
        assert_eq!(level(Quality::Minimum).ao, None);
    }

    #[test]
    fn twelve_pixel_text_keeps_its_render_pixels_at_every_level() {
        for quality in Quality::ALL {
            for pixel_ratio in [1.0_f32, 1.5, 2.0, 3.0] {
                let scale = level(quality).recipe().render_scale(pixel_ratio, false);
                let wanted = 12.0 * pixel_ratio.min(TEXT_DENSITY);
                assert!(
                    12.0 * pixel_ratio * scale >= wanted - 1e-3,
                    "{quality:?} at {pixel_ratio}x"
                );
            }
        }
    }
}
