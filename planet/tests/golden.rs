#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;
use std::path::PathBuf;

use zenith_core::scene::Scene;
use zenith_headless::{Headless, RenderSpec, Tolerance, assert_golden};

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn render_view(name: &str, commands: &[(&str, &[f32])]) -> Result<(), Box<dyn Error>> {
    render_frames(name, commands, 45)
}

fn render_frames(
    name: &str,
    commands: &[(&str, &[f32])],
    frames: u32,
) -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::planet(&mut headless, commands)?;
    let rendered = headless.render(&mut scene, &RenderSpec::new(640, 360, frames, 1.0 / 60.0))?;
    assert!(
        scene.ready(),
        "the Earth textures or streamed tiles were still loading after {frames} frames"
    );
    assert_golden(&golden_dir(), name, &rendered.image, Tolerance::default())?;
    Ok(())
}

#[test]
fn full_disc_in_daylight_matches_golden() -> Result<(), Box<dyn Error>> {
    render_view(
        "planet-disc",
        &[("view", &[8.0, 15.0, 20_000.0]), ("sun", &[12.0, -5.0])],
    )
}

#[test]
fn terminator_from_low_orbit_matches_golden() -> Result<(), Box<dyn Error>> {
    render_view(
        "planet-terminator",
        &[
            ("view", &[10.0, 0.0, 420.0, 90.0, 74.0, -12.0]),
            ("sun", &[5.0, 108.0]),
        ],
    )
}

#[test]
fn night_over_europe_matches_golden() -> Result<(), Box<dyn Error>> {
    render_view(
        "planet-night",
        &[("view", &[46.0, 12.0, 2_500.0]), ("sun", &[-20.0, -150.0])],
    )
}

#[test]
fn horizon_at_sunset_matches_golden() -> Result<(), Box<dyn Error>> {
    render_view(
        "planet-sunset",
        &[
            ("view", &[-5.0, -40.0, 350.0, 270.0, 82.0]),
            ("sun", &[-3.0, -138.0]),
        ],
    )
}

#[test]
fn coastline_sun_glint_matches_golden() -> Result<(), Box<dyn Error>> {
    render_view(
        "planet-glint",
        &[
            ("view", &[24.0, -78.0, 1_400.0, 0.0]),
            ("sun", &[22.0, -68.0]),
        ],
    )
}

#[test]
fn streamed_coast_from_low_orbit_matches_golden() -> Result<(), Box<dyn Error>> {
    render_frames(
        "planet-streamed-coast",
        &[
            ("detail", &[1.0]),
            ("imagery", &[1.0]),
            ("view", &[25.2, -79.6, 420.0, 180.0, 58.0]),
            ("sun", &[24.0, -82.0]),
        ],
        120,
    )
}
