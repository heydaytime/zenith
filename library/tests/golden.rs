#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;
use std::path::PathBuf;

use support::{Book, COVER, NIGHT};
use zenith_core::scene::Scene;
use zenith_headless::{Headless, RenderSpec, RgbaImage, Tolerance, assert_golden};

const DAY: [f32; 8] = [1512.0, 860.0, 620.0, 2170.0, 756.0, 430.0, 1.0, 1.0];

fn rendered(stage: &[f32; 8], books: &[Book]) -> Result<RgbaImage, Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::printed(&mut headless)?;
    scene.command("stage", stage)?;
    scene.command("volumes", &support::values(books))?;
    let rendered = headless.render(&mut scene, &RenderSpec::new(1134, 645, 4, 1.0 / 60.0))?;
    assert!(scene.ready(), "every bound print should have loaded");
    Ok(rendered.image)
}

fn golden(name: &str, stage: &[f32; 8], books: &[Book]) -> Result<(), Box<dyn Error>> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    assert_golden(
        &directory,
        name,
        &rendered(stage, books)?,
        Tolerance::default(),
    )?;
    Ok(())
}

#[test]
fn a_row_at_rest_by_night_matches_golden() -> Result<(), Box<dyn Error>> {
    golden("library-night", &NIGHT, &support::row(1.0))
}

#[test]
fn a_book_turning_by_day_among_leaning_books_matches_golden() -> Result<(), Box<dyn Error>> {
    let mut books = support::row(0.45);
    for book in &mut books {
        book.roll = 0.05;
    }
    golden("library-turning", &DAY, &books)
}

#[test]
fn a_book_tipped_forward_shows_its_headband_and_its_leaves_as_golden() -> Result<(), Box<dyn Error>>
{
    golden(
        "library-tipped",
        &NIGHT,
        &[Book {
            yaw: COVER + 0.75,
            pitch: 0.7,
            size: 1.1,
            thickness: 0.18,
            ..Book::default()
        }],
    )
}

#[test]
fn a_book_without_its_prints_stands_in_bare_cloth() -> Result<(), Box<dyn Error>> {
    let middle = |shown| -> Result<[u8; 4], Box<dyn Error>> {
        let image = rendered(
            &NIGHT,
            &[Book {
                shown,
                yaw: COVER,
                ..Book::default()
            }],
        )?;
        Ok(image.pixel(image.width / 2, image.height * 9 / 20))
    };
    let ([bare_red, _, bare_blue, _], [red, _, blue, _]) = (middle(0.0)?, middle(1.0)?);
    assert!(bare_blue > bare_red, "the bare cloth is the volume's blue");
    assert!(red > blue, "the printed disc is orange");
    Ok(())
}
