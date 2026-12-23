#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;

use zenith_core::ZenithError;
use zenith_headless::Headless;
use zenith_scenes::{AnyScene, names};

#[test]
fn an_unknown_scene_names_the_enabled_ones() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    match AnyScene::create("moon", &mut headless.init()) {
        Err(ZenithError::UnknownScene { name, enabled }) => {
            assert_eq!(name, "moon");
            assert_eq!(enabled, names().join(", "));
            Ok(())
        }
        other => Err(format!("expected UnknownScene, got {other:?}").into()),
    }
}
