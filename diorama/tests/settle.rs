#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;

use zenith_core::glam::UVec2;
use zenith_core::quality::Quality;
use zenith_core::scene::Scene;
use zenith_headless::Headless;

const SIZE: UVec2 = UVec2::new(320, 180);
const DT: f32 = 1.0 / 60.0;
const FRAMES_TO_SETTLE: u32 = 60;

#[test]
fn a_still_scene_stops_drawing_at_every_quality_level() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::printed(&mut headless)?;
    let target = headless.offscreen(SIZE);
    for quality in Quality::ALL {
        let recipe = scene.set_quality(quality);
        let mut frames = 0;
        while frames == 0 || !scene.settled() {
            assert!(
                frames < FRAMES_TO_SETTLE,
                "{} is still drawing after {frames} frames",
                quality.name()
            );
            let scale = recipe.render_scale(1.0, scene.at_rest());
            headless.frame(&mut scene, &target, DT, scale)?;
            frames += 1;
        }
    }
    Ok(())
}
