#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;
use std::f32::consts::PI;
use std::path::PathBuf;

use zenith_core::scene::Scene;
use zenith_headless::{Headless, RenderSpec, Tolerance, assert_golden};

fn golden(name: &str, commands: &[(&str, &[f32])]) -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::printed(&mut headless, 16)?;
    support::command(&mut scene, commands)?;
    let rendered = headless.render(&mut scene, &RenderSpec::new(640, 400, 48, 1.0 / 60.0))?;
    assert!(scene.ready(), "every bound texture should have loaded");
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    assert_golden(&directory, name, &rendered.image, Tolerance::default())?;
    Ok(())
}

#[test]
fn the_closed_magazine_on_the_table_matches_golden() -> Result<(), Box<dyn Error>> {
    golden("magazine-closed", &[])
}

#[test]
fn the_half_open_cover_matches_golden() -> Result<(), Box<dyn Error>> {
    golden(
        "magazine-cover-half-open",
        &[
            ("camera", &[0.9, 1.55, 1.9, 0.0, 0.15, 0.0, 30.0]),
            ("cover", &[PI / 2.0]),
        ],
    )
}

#[test]
fn an_open_spread_with_a_leaf_in_flight_matches_golden() -> Result<(), Box<dyn Error>> {
    golden(
        "magazine-open-turning",
        &[
            ("camera", &[0.0, 2.2, 1.55, -0.35, 0.0, 0.05, 32.0]),
            ("cover", &[PI]),
            ("leaf", &[0.0, PI]),
            ("leaf", &[1.0, PI]),
            ("leaf", &[2.0, PI]),
            ("leaf", &[3.0, 1.5, 1.4, 0.55]),
        ],
    )
}

#[test]
fn a_mirrored_book_held_in_the_air_matches_golden() -> Result<(), Box<dyn Error>> {
    golden(
        "magazine-held-mirrored",
        &[
            ("camera", &[0.0, 0.85, 2.6, 0.0, 0.62, 0.0, 28.0]),
            (
                "book",
                &[0.0, 0.62, 0.0, 0.0, -0.258_819, 0.0, 0.965_926, 1.0],
            ),
            ("binding", &[1.0]),
            ("focus", &[0.0]),
        ],
    )
}
