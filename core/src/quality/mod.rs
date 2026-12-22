mod governor;
mod refresh;
mod start;

pub use governor::{FrameSample, Governor, GovernorState};
pub use refresh::{REFRESH_RATES, Refresh};
pub use start::AdapterProfile;

pub const MIN_RENDER_SCALE: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Quality {
    Minimum,
    Low,
    Medium,
    High,
    Full,
}

impl Quality {
    pub const ALL: [Self; 5] = [
        Self::Minimum,
        Self::Low,
        Self::Medium,
        Self::High,
        Self::Full,
    ];
    pub const TOP: Self = Self::Full;
    pub const NAMES: &'static str = "full, high, medium, low or minimum";

    pub const fn name(self) -> &'static str {
        match self {
            Self::Minimum => "minimum",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Full => "full",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.name() == name)
    }

    pub const fn index(self) -> usize {
        self as usize
    }

    pub fn lower(self) -> Option<Self> {
        self.index().checked_sub(1).map(|index| Self::ALL[index])
    }

    pub fn higher(self) -> Option<Self> {
        Self::ALL.get(self.index() + 1).copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QualityMode {
    Auto,
    Pinned(Quality),
}

impl QualityMode {
    pub fn parse(mode: &str) -> Option<Self> {
        if mode == "auto" {
            return Some(Self::Auto);
        }
        Quality::parse(mode).map(Self::Pinned)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recipe {
    pub render_scale: f32,
    pub min_pixel_density: f32,
}

impl Recipe {
    pub const fn scaled(render_scale: f32) -> Self {
        Self {
            render_scale,
            min_pixel_density: 0.0,
        }
    }

    pub const fn resolution(quality: Quality) -> Self {
        Self::scaled(match quality {
            Quality::Full => 1.0,
            Quality::High => 0.85,
            Quality::Medium => 0.75,
            Quality::Low => 0.6,
            Quality::Minimum => 0.5,
        })
    }

    pub fn render_scale(&self, pixel_ratio: f32, at_rest: bool) -> f32 {
        if at_rest {
            return 1.0;
        }
        let floor = self.min_pixel_density / pixel_ratio.max(f32::EPSILON);
        self.render_scale.max(floor).clamp(MIN_RENDER_SCALE, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_order_from_minimum_to_full_and_parse_their_names() {
        for (index, level) in Quality::ALL.into_iter().enumerate() {
            assert_eq!(level.index(), index);
            assert_eq!(Quality::parse(level.name()), Some(level));
            assert_eq!(
                QualityMode::parse(level.name()),
                Some(QualityMode::Pinned(level))
            );
        }
        assert_eq!(Quality::Full.higher(), None);
        assert_eq!(Quality::Minimum.lower(), None);
        assert_eq!(Quality::High.lower(), Some(Quality::Medium));
        assert_eq!(QualityMode::parse("auto"), Some(QualityMode::Auto));
        assert_eq!(QualityMode::parse("ultra"), None);
    }

    #[test]
    fn the_pixel_density_floor_holds_the_render_scale_on_low_density_displays() {
        let recipe = Recipe {
            render_scale: 0.6,
            min_pixel_density: 1.5,
        };
        let cases = [(1.0, 1.0), (2.0, 0.75), (3.0, 0.6)];
        for (pixel_ratio, expected) in cases {
            assert!(
                (recipe.render_scale(pixel_ratio, false) - expected).abs() < 1e-6,
                "{pixel_ratio}"
            );
        }
        assert!((Recipe::scaled(0.1).render_scale(1.0, false) - MIN_RENDER_SCALE).abs() < 1e-6);
    }
}
