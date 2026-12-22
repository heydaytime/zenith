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
