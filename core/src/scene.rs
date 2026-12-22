use glam::UVec2;

use crate::Gpu;
use crate::ZenithError;
use crate::assets::{AssetServer, TextureHandle, TextureOptions};
use crate::frame::{FrameStats, FrameTime};
use crate::input::InputState;
use crate::quality::{Quality, Recipe};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Prints {
    #[default]
    Pages,
    Layers,
}

impl Prints {
    pub const fn options(self) -> TextureOptions {
        match self {
            Self::Pages => TextureOptions::COLOR,
            Self::Layers => TextureOptions::DATA,
        }
    }

    pub const fn premultiplied(self) -> bool {
        matches!(self, Self::Layers)
    }
}

#[derive(Debug)]
pub struct SceneInit<'a> {
    pub gpu: &'a Gpu,
    pub assets: &'a mut AssetServer,
    pub output_format: wgpu::TextureFormat,
}

#[derive(Debug)]
pub struct UpdateCx<'a> {
    pub gpu: &'a Gpu,
    pub time: FrameTime,
    pub input: &'a InputState,
    pub assets: &'a mut AssetServer,
    pub output_extent: UVec2,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderTarget<'a> {
    pub view: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub extent: UVec2,
}

#[derive(Debug)]
pub struct RenderCx<'a> {
    pub gpu: &'a Gpu,
    pub time: FrameTime,
    pub output: RenderTarget<'a>,
    pub render_scale: f32,
    pub assets: &'a AssetServer,
    pub stats: &'a mut FrameStats,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stillness {
    still_frames: u32,
    quiet_frames: u32,
    render_scale: Option<f32>,
}

impl Stillness {
    pub fn drew(&mut self, still: bool, render_scale: f32) {
        let rescaled = self.render_scale.replace(render_scale) != Some(render_scale);
        self.still_frames = if still {
            self.still_frames.saturating_add(1)
        } else {
            0
        };
        self.quiet_frames = if still && !rescaled {
            self.quiet_frames.saturating_add(1)
        } else {
            0
        };
    }

    pub const fn still_for(&self, frames: u32) -> bool {
        self.still_frames >= frames
    }

    pub const fn quiet_for(&self, frames: u32) -> bool {
        self.quiet_frames >= frames
    }
}

pub trait Scene {
    fn name(&self) -> &'static str;

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError>;

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError>;

    fn ready(&self) -> bool {
        true
    }

    fn presentable(&self) -> bool {
        false
    }

    fn set_quality(&mut self, quality: Quality) -> Recipe {
        Recipe::resolution(quality)
    }

    fn settled(&self) -> bool {
        false
    }

    fn at_rest(&self) -> bool {
        false
    }

    fn command(&mut self, command: &str, _arguments: &[f32]) -> Result<(), ZenithError> {
        Err(ZenithError::UnknownCommand {
            scene: self.name(),
            command: command.to_owned(),
        })
    }

    fn prints(&self) -> Prints {
        Prints::Pages
    }

    fn bind_texture(
        &mut self,
        _assets: &mut AssetServer,
        _slot: u32,
        _path: &str,
    ) -> Result<(), ZenithError> {
        Err(ZenithError::UnknownCommand {
            scene: self.name(),
            command: "bind_texture".to_owned(),
        })
    }

    fn unbind_texture(&mut self, _assets: &mut AssetServer, _slot: u32) -> Result<(), ZenithError> {
        Err(ZenithError::UnknownCommand {
            scene: self.name(),
            command: "unbind_texture".to_owned(),
        })
    }

    fn bound_texture(&self, _slot: u32) -> Result<TextureHandle, ZenithError> {
        Err(ZenithError::UnknownCommand {
            scene: self.name(),
            command: "bound_texture".to_owned(),
        })
    }

    fn query(&self, query: &str, _values: &mut [f32]) -> Result<usize, ZenithError> {
        Err(ZenithError::UnknownQuery {
            scene: self.name(),
            query: query.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REST: u32 = 2;
    const SETTLE: u32 = 12;

    #[test]
    fn a_still_scene_settles_at_every_quality_level() {
        for quality in Quality::ALL {
            let recipe = Recipe::resolution(quality);
            let mut stillness = Stillness::default();
            for _ in 0..=REST + SETTLE {
                let scale = recipe.render_scale(1.0, stillness.still_for(REST));
                stillness.drew(true, scale);
            }
            assert!(stillness.quiet_for(SETTLE), "{}", quality.name());
        }
    }

    #[test]
    fn a_move_ends_the_rest_and_a_new_scale_only_the_quiet() {
        let mut stillness = Stillness::default();
        for _ in 0..=SETTLE {
            stillness.drew(true, 0.5);
        }
        stillness.drew(true, 1.0);
        assert!(stillness.still_for(REST) && !stillness.quiet_for(1));
        stillness.drew(false, 1.0);
        assert!(!stillness.still_for(1));
    }
}
