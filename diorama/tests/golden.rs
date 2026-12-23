#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;
use std::path::PathBuf;

use support::{PLATE, Sheet};
use zenith_core::scene::Scene;
use zenith_diorama::Blend;
use zenith_headless::{Headless, RenderSpec, RgbaImage, Tolerance, assert_golden};

fn rendered(sheets: &[Sheet], look: &[f32; 5]) -> Result<RgbaImage, Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::printed(&mut headless)?;
    scene.command("sheets", &support::values(sheets))?;
    scene.command("look", look)?;
    let rendered = headless.render(&mut scene, &RenderSpec::new(960, 540, 4, 1.0 / 60.0))?;
    assert!(scene.ready(), "every bound print should have loaded");
    Ok(rendered.image)
}

fn golden(name: &str, sheets: &[Sheet], look: &[f32; 5]) -> Result<(), Box<dyn Error>> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    assert_golden(
        &directory,
        name,
        &rendered(sheets, look)?,
        Tolerance::default(),
    )?;
    Ok(())
}

#[test]
fn the_sheets_at_rest_match_golden() -> Result<(), Box<dyn Error>> {
    golden("diorama-rest", &support::sheets(), &support::REST)
}

#[test]
fn a_turned_camera_parts_the_sheets_as_golden() -> Result<(), Box<dyn Error>> {
    golden(
        "diorama-turned",
        &support::sheets(),
        &[0.16, -0.1, 0.0, 0.0, 3.0],
    )
}

#[test]
fn an_arriving_scene_racks_into_focus_as_golden() -> Result<(), Box<dyn Error>> {
    golden(
        "diorama-arriving",
        &support::sheets(),
        &[0.0, 0.0, -150.0, 15.0, 0.0],
    )
}

#[test]
fn a_reveal_cuts_the_sheet_and_its_shadow_as_golden() -> Result<(), Box<dyn Error>> {
    let mut sheets = support::sheets();
    for sheet in &mut sheets[2..5] {
        sheet.window = [-1.0e6, 600.0, 1.0e6, 1.0e6];
    }
    golden("diorama-reveal", &sheets, &support::REST)
}

#[test]
fn a_turned_camera_never_shows_past_a_sheet_that_fills_the_frame() -> Result<(), Box<dyn Error>> {
    let plate = [Sheet {
        depth: -0.4,
        bleed: [80.0; 4],
        ..Sheet::default()
    }];
    for look in [
        [0.13, 0.08, 0.0, 0.0, 0.0],
        [-0.13, -0.08, 0.0, 0.0, 0.0],
        [0.16, -0.16, 0.0, 0.0, 0.0],
    ] {
        let image = rendered(&plate, &look)?;
        let (right, bottom) = (image.width - 1, image.height - 1);
        for (x, y) in [(0, 0), (right, 0), (0, bottom), (right, bottom)] {
            let [red, _, blue, _] = image.pixel(x, y);
            let share = f32::from(red) / f32::from(blue.max(1));
            assert!(
                (share - PLATE[0] / PLATE[2]).abs() < 0.08,
                "the corner {x},{y} at {look:?} is not the plate: {:?}",
                image.pixel(x, y)
            );
        }
    }
    Ok(())
}

#[test]
fn an_overlay_lifts_a_dark_sheet_by_its_light_channels_and_sinks_it_by_its_dark_ones()
-> Result<(), Box<dyn Error>> {
    let plate = Sheet {
        lifts: [0.0; 4],
        ..Sheet::default()
    };
    let tint = Sheet {
        slot: 3,
        blend: Blend::Overlay,
        ..plate
    };
    let under = rendered(&[plate], &support::REST)?.pixel(480, 270);
    let over = rendered(&[plate, tint], &support::REST)?.pixel(480, 270);
    let [red, green, blue] = [0.95, 0.4, 0.35].map(|value| 1.0 + 0.7 * (2.0 * value - 1.0));
    for (channel, wanted) in [red, green, blue].into_iter().enumerate() {
        let share = f32::from(over[channel]) / f32::from(under[channel]);
        assert!(
            (share - wanted).abs() < 0.08,
            "channel {channel} went from {under:?} to {over:?}, not {wanted} times"
        );
    }
    Ok(())
}
