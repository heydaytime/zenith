#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::error::Error;
use std::path::PathBuf;

use zenith_core::scene::Scene;
use zenith_forge::ForgeScene;
use zenith_headless::{Headless, RenderSpec, RgbaImage, Tolerance, assert_golden, compare};

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn render(
    headless: &mut Headless,
    commands: &[(&str, &[f32])],
    frames: u32,
) -> Result<(RgbaImage, ForgeScene), Box<dyn Error>> {
    let mut scene = ForgeScene::new(&mut headless.init())?;
    for (command, arguments) in commands {
        scene.command(command, arguments)?;
    }
    let rendered = headless.render(&mut scene, &RenderSpec::new(640, 360, frames, 1.0 / 60.0))?;
    Ok((rendered.image, scene))
}

fn render_forge(name: &str, commands: &[(&str, &[f32])]) -> Result<(), Box<dyn Error>> {
    common::require_assets()?;
    let mut headless = Headless::new()?;
    let (image, scene) = render(&mut headless, commands, 90)?;
    let mut ready = [0.0];
    scene.query("ready", &mut ready)?;
    assert_eq!(
        ready,
        [1.0],
        "the environment and helmet should be ready after 90 frames"
    );
    assert_golden(&golden_dir(), name, &image, Tolerance::default())?;
    Ok(())
}

#[test]
fn forge_hero_matches_golden() -> Result<(), Box<dyn Error>> {
    render_forge("forge-hero", &[("view", &[0.0])])
}

#[test]
fn forge_close_up_matches_golden() -> Result<(), Box<dyn Error>> {
    render_forge("forge-close", &[("view", &[1.0]), ("dof", &[1.0])])
}

#[test]
fn forge_overview_matches_golden() -> Result<(), Box<dyn Error>> {
    render_forge("forge-overview", &[("view", &[3.0]), ("lights", &[1024.0])])
}

#[test]
fn forge_low_light_floor_matches_golden() -> Result<(), Box<dyn Error>> {
    render_forge(
        "forge-floor",
        &[
            ("view", &[2.0]),
            ("instances", &[2000.0]),
            ("sun", &[200.0, 12.0]),
        ],
    )
}

#[test]
fn forge_push_in_matches_golden() -> Result<(), Box<dyn Error>> {
    render_forge("forge-push", &[("shot", &[0.0])])
}

fn render_shot_after_loading(index: f32) -> Result<(RgbaImage, [f32; 2]), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let (_, mut scene) = render(&mut headless, &[("view", &[4.0])], 90)?;
    let mut ready = [0.0];
    scene.query("ready", &mut ready)?;
    assert_eq!(ready, [1.0]);
    scene.command("shot", &[index])?;
    let rendered = headless.render(&mut scene, &RenderSpec::new(640, 360, 150, 1.0 / 60.0))?;
    let mut shot = [0.0; 2];
    scene.query("shot", &mut shot)?;
    Ok((rendered.image, shot))
}

#[test]
fn a_scripted_shot_renders_the_same_frame_every_time() -> Result<(), Box<dyn Error>> {
    common::require_assets()?;
    let (first, shot) = render_shot_after_loading(3.0)?;
    let (second, _) = render_shot_after_loading(3.0)?;
    assert_eq!(shot[0], 3.0);
    assert!((shot[1] - 0.25).abs() < 1.0e-3, "progress {}", shot[1]);
    let (comparison, _) = compare(&second, &first, Tolerance::REPEAT.pixel_threshold);
    assert!(Tolerance::REPEAT.accepts(&comparison), "{comparison:?}");
    Ok(())
}
