#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;
use std::path::PathBuf;

use zenith_core::ZenithError;
use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_headless::{Headless, HeadlessError, RenderSpec, Tolerance, assert_golden};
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

#[test]
fn frames_in_flight_arrive_in_order_and_unchanged() -> Result<(), Box<dyn Error>> {
    const FRAMES: usize = 8;
    const DT: f32 = 1.0 / 30.0;
    for size in [UVec2::new(320, 180), UVec2::new(321, 181)] {
        let mut headless = Headless::new()?;
        let mut scene = PoolScene::new(&headless.init());
        let target = headless.offscreen(size);
        let mut waited = Vec::new();
        for _ in 0..FRAMES {
            headless.frame(&mut scene, &target, DT, 1.0)?;
            waited.push(headless.read(&target)?.pixels);
        }
        let mut headless = Headless::new()?;
        let mut scene = PoolScene::new(&headless.init());
        let mut reel = headless.reel(size, 3);
        let mut recorded = Vec::new();
        let mut keep = |pixels: &[u8]| -> Result<(), HeadlessError> {
            recorded.push(pixels.to_vec());
            Ok(())
        };
        for _ in 0..FRAMES {
            headless.record(&mut scene, &mut reel, DT, 1.0, &mut keep)?;
        }
        assert_eq!(reel.in_flight(), 3);
        headless.finish(&mut reel, &mut keep)?;
        assert_eq!(reel.in_flight(), 0);
        assert!(recorded == waited, "{size} differs");
        assert!(waited[0] != waited[FRAMES - 1], "nothing moved");
    }
    Ok(())
}
