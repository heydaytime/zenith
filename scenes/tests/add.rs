#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;

use zenith_core::ZenithError;
use zenith_core::scene::{RenderCx, Scene, UpdateCx};
use zenith_headless::Headless;
use zenith_scenes::{AnyScene, add, names};

struct Blank;

impl Scene for Blank {
    fn name(&self) -> &'static str {
        "blank"
    }

    fn update(&mut self, _: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        Ok(())
    }

    fn render(&mut self, _: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        Ok(())
    }
}

#[test]
fn a_scene_from_another_crate_is_made_by_its_name() -> Result<(), Box<dyn Error>> {
    add("blank", |_| Ok(Box::new(Blank)));
    let mut headless = Headless::new()?;
    let scene = AnyScene::create("blank", &mut headless.init())?;
    assert_eq!(scene.name(), "blank");
    assert!(names().contains(&"blank"));
    Ok(())
}
