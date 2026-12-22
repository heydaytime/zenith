#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;

use zenith_atlas::AtlasScene;
use zenith_core::scene::Scene;
use zenith_headless::{Headless, RenderSpec, Tolerance, assert_golden};

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn render_view(name: &str, commands: &[(&str, &[f32])]) -> Result<(), Box<dyn std::error::Error>> {
    let mut headless = Headless::new()?;
    let mut scene = AtlasScene::new(&mut headless.init())?;
    for (command, arguments) in commands {
        scene.command(command, arguments)?;
    }
    let rendered = headless.render(&mut scene, &RenderSpec::new(640, 360, 90, 1.0 / 60.0))?;
    assert_golden(&golden_dir(), name, &rendered.image, Tolerance::default())?;
    Ok(())
}

#[test]
fn the_whole_world_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_view("atlas-world", &[("view", &[0.0, 0.0, 0.0])])
}

#[test]
fn a_region_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_view("atlas-region", &[("view", &[12.0, 44.0, 3.4])])
}

#[test]
fn one_to_one_at_the_finest_level_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_view("atlas-street", &[("view", &[-122.3, 37.7, 7.077])])
}

#[test]
fn the_debug_view_tints_pages_by_level() -> Result<(), Box<dyn std::error::Error>> {
    render_view(
        "atlas-debug",
        &[
            ("view", &[30.0, 30.0, 4.5]),
            ("debug", &[1.0]),
            ("blend", &[1.0]),
        ],
    )
}

fn probe_texel(index: u32) -> [u8; 4] {
    let value = index * 17;
    [
        (value % 256) as u8,
        (255 - value % 256) as u8,
        (value * 7 % 256) as u8,
        [0, 1, 127, 128, 254, 255][index as usize % 6],
    ]
}

#[test]
fn the_probe_draws_exact_bytes() -> Result<(), Box<dyn std::error::Error>> {
    let mut headless = Headless::new()?;
    let mut scene = AtlasScene::new(&mut headless.init())?;
    scene.command("probe", &[1.0])?;
    let rendered = headless.render(&mut scene, &RenderSpec::new(640, 360, 4, 1.0 / 60.0))?;
    let mut ready = [0.0];
    scene.query("probe", &mut ready)?;
    assert_eq!(ready, [4.0]);
    for patch in 0..8_u32 {
        for texel in 0..15_u32 {
            let x = 8 + patch * 48 + (texel % 5) * 8 + 4;
            let y = 8 + (texel / 5) * 8 + 4;
            let expected = probe_texel(texel);
            let shown = if patch % 2 == 1 {
                [expected[3]; 3]
            } else {
                [expected[0], expected[1], expected[2]]
            };
            let actual = rendered.image.pixel(x, y);
            let tolerance = u8::from(patch / 2 == 2);
            for channel in 0..3 {
                assert!(
                    actual[channel].abs_diff(shown[channel]) <= tolerance,
                    "patch {patch} texel {texel}: {actual:?} against {shown:?}"
                );
            }
        }
    }
    assert_golden(
        &golden_dir(),
        "atlas-probe",
        &rendered.image,
        Tolerance::default(),
    )?;
    Ok(())
}
