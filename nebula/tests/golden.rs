#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;

use zenith_core::scene::Scene;
use zenith_headless::{Headless, RenderSpec, Tolerance, assert_golden};
use zenith_nebula::NebulaScene;

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn render_nebula(
    name: &str,
    commands: &[(&str, &[f32])],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut headless = Headless::new()?;
    let mut scene = NebulaScene::new(&mut headless.init())?;
    scene.command("cycle", &[0.0])?;
    scene.command("spin", &[0.0])?;
    for (command, arguments) in commands {
        scene.command(command, arguments)?;
    }
    let rendered = headless.render(&mut scene, &RenderSpec::new(640, 360, 90, 1.0 / 60.0))?;
    assert_golden(&golden_dir(), name, &rendered.image, Tolerance::default())?;
    Ok(())
}

#[test]
fn galaxy_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_nebula("nebula-galaxy", &[])
}

#[test]
fn galaxy_from_above_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_nebula("nebula-galaxy-top", &[("view", &[1.0, 0.0])])
}

#[test]
fn shell_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_nebula("nebula-shell", &[("shape", &[1.0])])
}

#[test]
fn knot_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_nebula("nebula-knot", &[("shape", &[2.0])])
}

#[test]
fn cloud_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_nebula("nebula-cloud", &[("shape", &[3.0])])
}

#[test]
fn burst_with_trails_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_nebula(
        "nebula-burst-trails",
        &[
            ("count", &[262_144.0]),
            ("trails", &[0.85]),
            ("burst", &[1.5]),
        ],
    )
}
