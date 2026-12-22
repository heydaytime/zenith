#![cfg(not(target_arch = "wasm32"))]

use zenith_core::scene::Scene;
use zenith_headless::{Headless, RenderSpec, RgbaImage, Tolerance, compare};
use zenith_nebula::{NebulaScene, REEL_SECONDS, SHOTS};

const DT: f32 = 1.0 / 60.0;

fn shot_frame(
    shot: usize,
    frames: u32,
) -> Result<(RgbaImage, [f32; 4]), Box<dyn std::error::Error>> {
    let mut headless = Headless::new()?;
    let mut scene = NebulaScene::new(&mut headless.init())?;
    scene.command("shot", &[shot as f32])?;
    let rendered = headless.render(&mut scene, &RenderSpec::new(320, 180, frames, DT))?;
    let mut progress = [0.0; 4];
    scene.query("shot", &mut progress)?;
    Ok((rendered.image, progress))
}

#[test]
fn a_scripted_shot_renders_the_same_frames_every_time() -> Result<(), Box<dyn std::error::Error>> {
    let frames = 45;
    let (first, progress) = shot_frame(3, frames)?;
    let (second, _) = shot_frame(3, frames)?;
    let (comparison, _) = compare(&second, &first, Tolerance::REPEAT.pixel_threshold);
    assert!(Tolerance::REPEAT.accepts(&comparison), "{comparison:?}");
    let clock = SHOTS[3].start + frames as f32 * DT;
    assert_eq!((progress[0], progress[3]), (3.0, REEL_SECONDS));
    assert!((progress[2] - clock).abs() < 1.0e-3, "{progress:?}");
    Ok(())
}

#[test]
fn stopping_the_reel_clears_its_progress() -> Result<(), Box<dyn std::error::Error>> {
    let mut headless = Headless::new()?;
    let mut scene = NebulaScene::new(&mut headless.init())?;
    scene.command("shot", &[1.0])?;
    scene.command("shot", &[])?;
    let mut progress = [0.0; 4];
    scene.query("shot", &mut progress)?;
    assert_eq!(progress, [-1.0, 0.0, 0.0, REEL_SECONDS]);
    assert!(scene.command("shot", &[5.0]).is_err());
    Ok(())
}
