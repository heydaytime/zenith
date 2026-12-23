use std::sync::{PoisonError, RwLock};

use zenith_core::ZenithError;
use zenith_core::assets::{AssetServer, TextureHandle};
use zenith_core::quality::{Quality, Recipe};
use zenith_core::scene::{Prints, RenderCx, Scene, SceneInit, UpdateCx};

pub type CreateScene = fn(&mut SceneInit<'_>) -> Result<Box<dyn Scene>, ZenithError>;

static ADDED: RwLock<Vec<(&'static str, CreateScene)>> = RwLock::new(Vec::new());

const BUILT_IN: &[&str] = &[
    #[cfg(feature = "lab")]
    "lab",
    #[cfg(feature = "planet")]
    "planet",
    #[cfg(feature = "forge")]
    "forge",
    #[cfg(feature = "nebula")]
    "nebula",
    #[cfg(feature = "atlas")]
    "atlas",
    #[cfg(feature = "magazine")]
    "magazine",
    #[cfg(feature = "diorama")]
    "diorama",
    #[cfg(feature = "library")]
    "library",
    #[cfg(feature = "pool")]
    "pool",
    #[cfg(feature = "pottery")]
    "pottery",
];

pub fn add(name: &'static str, create: CreateScene) {
    ADDED
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .push((name, create));
}

pub fn names() -> Vec<&'static str> {
    let added = ADDED.read().unwrap_or_else(PoisonError::into_inner);
    BUILT_IN
        .iter()
        .copied()
        .chain(added.iter().map(|(name, _)| *name))
        .collect()
}

fn added(name: &str) -> Option<CreateScene> {
    ADDED
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, create)| *create)
}

pub struct AddedScene(Box<dyn Scene>);

impl std::fmt::Debug for AddedScene {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("AddedScene")
            .field(&self.0.name())
            .finish()
    }
}

#[derive(Debug)]
pub enum AnyScene {
    Added(AddedScene),
    #[cfg(feature = "lab")]
    Lab(Box<zenith_lab::LabScene>),
    #[cfg(feature = "planet")]
    Planet(Box<zenith_planet::PlanetScene>),
    #[cfg(feature = "forge")]
    Forge(Box<zenith_forge::ForgeScene>),
    #[cfg(feature = "nebula")]
    Nebula(Box<zenith_nebula::NebulaScene>),
    #[cfg(feature = "atlas")]
    Atlas(Box<zenith_atlas::AtlasScene>),
    #[cfg(feature = "magazine")]
    Magazine(Box<zenith_magazine::MagazineScene>),
    #[cfg(feature = "diorama")]
    Diorama(Box<zenith_diorama::DioramaScene>),
    #[cfg(feature = "library")]
    Library(Box<zenith_library::LibraryScene>),
    #[cfg(feature = "pool")]
    Pool(Box<zenith_pool::PoolScene>),
    #[cfg(feature = "pottery")]
    Pottery(Box<zenith_pottery::PotteryScene>),
}

impl AnyScene {
    pub fn create(name: &str, init: &mut SceneInit<'_>) -> Result<Self, ZenithError> {
        if let Some(create) = added(name) {
            return create(init).map(|scene| Self::Added(AddedScene(scene)));
        }
        match name {
            #[cfg(feature = "lab")]
            "lab" => Ok(Self::Lab(Box::new(zenith_lab::LabScene::new(init)?))),
            #[cfg(feature = "planet")]
            "planet" => Ok(Self::Planet(Box::new(zenith_planet::PlanetScene::new(
                init,
            )?))),
            #[cfg(feature = "forge")]
            "forge" => Ok(Self::Forge(Box::new(zenith_forge::ForgeScene::new(init)?))),
            #[cfg(feature = "nebula")]
            "nebula" => Ok(Self::Nebula(Box::new(zenith_nebula::NebulaScene::new(
                init,
            )?))),
            #[cfg(feature = "atlas")]
            "atlas" => Ok(Self::Atlas(Box::new(zenith_atlas::AtlasScene::new(init)?))),
            #[cfg(feature = "magazine")]
            "magazine" => Ok(Self::Magazine(Box::new(
                zenith_magazine::MagazineScene::new(init)?,
            ))),
            #[cfg(feature = "diorama")]
            "diorama" => Ok(Self::Diorama(Box::new(zenith_diorama::DioramaScene::new(
                init,
            )?))),
            #[cfg(feature = "library")]
            "library" => Ok(Self::Library(Box::new(zenith_library::LibraryScene::new(
                init,
            )?))),
            #[cfg(feature = "pool")]
            "pool" => Ok(Self::Pool(Box::new(zenith_pool::PoolScene::new(init)))),
            #[cfg(feature = "pottery")]
            "pottery" => Ok(Self::Pottery(Box::new(zenith_pottery::PotteryScene::new(
                init,
            )?))),
            _ => Err(ZenithError::UnknownScene {
                name: name.to_owned(),
                enabled: names().join(", "),
            }),
        }
    }

    fn inner(&mut self) -> &mut dyn Scene {
        match self {
            Self::Added(scene) => scene.0.as_mut(),
            #[cfg(feature = "lab")]
            Self::Lab(scene) => scene.as_mut(),
            #[cfg(feature = "planet")]
            Self::Planet(scene) => scene.as_mut(),
            #[cfg(feature = "forge")]
            Self::Forge(scene) => scene.as_mut(),
            #[cfg(feature = "nebula")]
            Self::Nebula(scene) => scene.as_mut(),
            #[cfg(feature = "atlas")]
            Self::Atlas(scene) => scene.as_mut(),
            #[cfg(feature = "magazine")]
            Self::Magazine(scene) => scene.as_mut(),
            #[cfg(feature = "diorama")]
            Self::Diorama(scene) => scene.as_mut(),
            #[cfg(feature = "library")]
            Self::Library(scene) => scene.as_mut(),
            #[cfg(feature = "pool")]
            Self::Pool(scene) => scene.as_mut(),
            #[cfg(feature = "pottery")]
            Self::Pottery(scene) => scene.as_mut(),
        }
    }

    fn inner_ref(&self) -> &dyn Scene {
        match self {
            Self::Added(scene) => scene.0.as_ref(),
            #[cfg(feature = "lab")]
            Self::Lab(scene) => scene.as_ref(),
            #[cfg(feature = "planet")]
            Self::Planet(scene) => scene.as_ref(),
            #[cfg(feature = "forge")]
            Self::Forge(scene) => scene.as_ref(),
            #[cfg(feature = "nebula")]
            Self::Nebula(scene) => scene.as_ref(),
            #[cfg(feature = "atlas")]
            Self::Atlas(scene) => scene.as_ref(),
            #[cfg(feature = "magazine")]
            Self::Magazine(scene) => scene.as_ref(),
            #[cfg(feature = "diorama")]
            Self::Diorama(scene) => scene.as_ref(),
            #[cfg(feature = "library")]
            Self::Library(scene) => scene.as_ref(),
            #[cfg(feature = "pool")]
            Self::Pool(scene) => scene.as_ref(),
            #[cfg(feature = "pottery")]
            Self::Pottery(scene) => scene.as_ref(),
        }
    }
}

impl Scene for AnyScene {
    fn name(&self) -> &'static str {
        self.inner_ref().name()
    }

    fn ready(&self) -> bool {
        self.inner_ref().ready()
    }

    fn presentable(&self) -> bool {
        self.inner_ref().presentable()
    }

    fn set_quality(&mut self, quality: Quality) -> Recipe {
        self.inner().set_quality(quality)
    }

    fn settled(&self) -> bool {
        self.inner_ref().settled()
    }

    fn at_rest(&self) -> bool {
        self.inner_ref().at_rest()
    }

    fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
        self.inner().command(command, arguments)
    }

    fn query(&self, query: &str, values: &mut [f32]) -> Result<usize, ZenithError> {
        self.inner_ref().query(query, values)
    }

    fn prints(&self) -> Prints {
        self.inner_ref().prints()
    }

    fn bind_texture(
        &mut self,
        assets: &mut AssetServer,
        slot: u32,
        path: &str,
    ) -> Result<(), ZenithError> {
        self.inner().bind_texture(assets, slot, path)
    }

    fn unbind_texture(&mut self, assets: &mut AssetServer, slot: u32) -> Result<(), ZenithError> {
        self.inner().unbind_texture(assets, slot)
    }

    fn bound_texture(&self, slot: u32) -> Result<TextureHandle, ZenithError> {
        self.inner_ref().bound_texture(slot)
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        self.inner().update(cx)
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        self.inner().render(cx)
    }
}
