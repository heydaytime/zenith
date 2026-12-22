#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;
use std::path::PathBuf;

use zenith_core::ZenithError;
use zenith_core::scene::Scene;
use zenith_headless::{Headless, RenderSpec, Tolerance, assert_golden};
use zenith_pottery::PotteryScene;

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

#[test]
fn window_light_falls_across_the_table() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = PotteryScene::new(&headless.init())?;
    let spec = RenderSpec::new(960, 540, 60, 1.0 / 60.0);
    let rendered = headless.render(&mut scene, &spec)?;
    assert!(scene.ready());
    assert_golden(
        &golden_dir(),
        "pottery",
        &rendered.image,
        Tolerance::default(),
    )?;
    Ok(())
}

#[test]
fn orbit_takes_a_pose_and_an_optional_flight() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = PotteryScene::new(&headless.init())?;
    scene.command("orbit", &[0.1, 0.2, 9.0])?;
    scene.command("orbit", &[0.1, 0.2, 9.0, 2.0])?;
    for wrong in [&[][..], &[0.1, 0.2, 0.0], &[0.1, 0.2, 9.0, 2.0, 1.0]] {
        assert!(matches!(
            scene.command("orbit", wrong),
            Err(ZenithError::BadCommand { .. })
        ));
    }
    Ok(())
}
