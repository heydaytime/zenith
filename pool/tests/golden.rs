#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;
use std::path::PathBuf;

use zenith_core::ZenithError;
use zenith_core::scene::Scene;
use zenith_headless::{Headless, RenderSpec, Tolerance, assert_golden};
use zenith_pool::PoolScene;

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

#[test]
fn raindrops_cross_the_pool_and_bend_its_light() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = PoolScene::new(&headless.init());
    let spec = RenderSpec::new(960, 540, 300, 1.0 / 60.0);
    let rendered = headless.render(&mut scene, &spec)?;
    assert_golden(&golden_dir(), "pool", &rendered.image, Tolerance::default())?;
    Ok(())
}

#[test]
fn rain_takes_one_number_of_seconds() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = PoolScene::new(&headless.init());
    scene.command("rain", &[0.0])?;
    for wrong in [&[][..], &[-1.0], &[1.0, 2.0]] {
        assert!(matches!(
            scene.command("rain", wrong),
            Err(ZenithError::BadCommand { .. })
        ));
    }
    Ok(())
}
