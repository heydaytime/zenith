#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;

use zenith_core::quality::Quality;
use zenith_core::scene::Scene;
use zenith_headless::{Headless, RenderSpec, Tolerance, assert_golden};
use zenith_lab::LabScene;

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn render_lab(name: &str, quality: Quality) -> Result<(), Box<dyn std::error::Error>> {
    render_lab_with(name, quality, &[])
}

fn render_lab_with(
    name: &str,
    quality: Quality,
    commands: &[(&str, &[f32])],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut headless = Headless::new()?;
    let mut scene = LabScene::new(&mut headless.init())?;
    for (command, arguments) in commands {
        scene.command(command, arguments)?;
    }
    let mut spec = RenderSpec::new(640, 360, 45, 1.0 / 60.0);
    spec.quality = quality;
    let rendered = headless.render(&mut scene, &spec)?;
    assert_golden(&golden_dir(), name, &rendered.image, Tolerance::default())?;
    Ok(())
}

#[test]
fn lab_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_lab("lab", Quality::TOP)
}

#[test]
fn lab_at_medium_quality_upscales_from_three_quarters_and_matches_golden()
-> Result<(), Box<dyn std::error::Error>> {
    render_lab("lab-scale-0.75", Quality::Medium)
}

#[test]
fn lab_taa_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_lab_with(
        "lab-taa",
        Quality::TOP,
        &[("props", &[1.0]), ("taa", &[1.0])],
    )
}

#[test]
fn lab_dof_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_lab_with(
        "lab-dof",
        Quality::TOP,
        &[("props", &[1.0]), ("dof", &[1.0])],
    )
}

#[test]
fn lab_ao_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_lab_with(
        "lab-ao",
        Quality::TOP,
        &[("props", &[1.0]), ("ao", &[1.0]), ("ao_composite", &[1.0])],
    )
}

#[test]
fn lab_exposure_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_lab_with(
        "lab-exposure",
        Quality::TOP,
        &[("props", &[1.0]), ("exposure", &[1.0])],
    )
}

#[test]
fn lab_grade_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_lab_with(
        "lab-grade",
        Quality::TOP,
        &[
            ("props", &[1.0]),
            ("wb", &[25.0, 5.0]),
            ("lift", &[0.002, 0.0, 0.004]),
            ("gain", &[1.05, 1.0, 0.96]),
            ("saturation", &[1.1]),
            ("ca", &[1.0]),
            ("grain", &[0.035]),
        ],
    )
}

#[test]
fn lab_upscale_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_lab_with(
        "lab-upscale",
        Quality::TOP,
        &[
            ("props", &[1.0]),
            ("msaa", &[0.0]),
            ("scale", &[0.5]),
            ("upscale", &[1.0]),
        ],
    )
}

#[test]
fn lab_motion_blur_matches_golden() -> Result<(), Box<dyn std::error::Error>> {
    render_lab_with(
        "lab-motion-blur",
        Quality::TOP,
        &[
            ("props", &[1.0]),
            ("orbit", &[3.0]),
            ("motion_blur", &[1.0]),
        ],
    )
}
