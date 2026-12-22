#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;
use std::f32::consts::{FRAC_1_SQRT_2, PI};
use std::path::PathBuf;

use zenith_core::quality::Quality;
use zenith_core::scene::Scene;
use zenith_headless::{Headless, RenderSpec, RgbaImage};
use zenith_magazine::MagazineScene;

const PRINT: (u32, u32) = (768, 1024);
const FINE_TEXELS: u32 = 6;
const WIDE_TEXELS: u32 = 96;
const FIRST_LEAF_BACK: u32 = 17;
const SECOND_LEAF_FRONT: u32 = 18;
const FRAMES: u32 = 64;
const OUTPUT: (u32, u32) = (900, 620);
const FINE: std::ops::Range<u32> = 540..620;
const WIDE: std::ops::Range<u32> = 690..800;
const ROWS: std::ops::Range<u32> = 280..340;

fn stripes() -> Result<PathBuf, Box<dyn Error>> {
    let (width, height) = PRINT;
    let pixels = (0..height)
        .flat_map(|_| 0..width)
        .flat_map(|x| {
            let period = if x < width / 2 {
                FINE_TEXELS
            } else {
                WIDE_TEXELS
            };
            let ink = if x % period < period / 2 { 40 } else { 220 };
            [ink, ink, ink, 255]
        })
        .collect();
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("magazine-stripes.png");
    RgbaImage {
        width,
        height,
        pixels,
    }
    .save_png(&path)?;
    Ok(path)
}

fn spread(image: &RgbaImage, columns: std::ops::Range<u32>) -> f32 {
    let mut total = 0.0;
    for y in ROWS {
        let row: Vec<f32> = columns
            .clone()
            .map(|x| f32::from(image.pixels[((y * image.width + x) * 4 + 1) as usize]))
            .collect();
        let mean = row.iter().sum::<f32>() / row.len() as f32;
        total +=
            (row.iter().map(|value| (value - mean).powi(2)).sum::<f32>() / row.len() as f32).sqrt();
    }
    total / ROWS.len() as f32
}

#[test]
fn a_page_at_rest_keeps_the_detail_of_its_print_at_every_level() -> Result<(), Box<dyn Error>> {
    let stripes = stripes()?;
    let path = stripes.to_string_lossy();
    for quality in Quality::ALL {
        let mut headless = Headless::new()?;
        let mut scene = MagazineScene::new(&mut headless.init())?;
        for slot in [FIRST_LEAF_BACK, SECOND_LEAF_FRONT] {
            scene.bind_texture(headless.assets(), slot, &path)?;
        }
        let pose: [(&str, &[f32]); 5] = [
            ("focus", &[0.0]),
            ("cover", &[PI]),
            ("leaf", &[0.0, PI]),
            (
                "camera",
                &[-0.375, 2.4, 0.0, -0.375, 0.0, 0.0, 0.0, 0.0, -1.0, 28.0],
            ),
            (
                "book",
                &[
                    0.0,
                    0.041_25,
                    0.0,
                    -FRAC_1_SQRT_2,
                    0.0,
                    0.0,
                    FRAC_1_SQRT_2,
                    1.0,
                ],
            ),
        ];
        for (name, arguments) in pose {
            scene.command(name, arguments)?;
        }
        let spec = RenderSpec {
            quality,
            pixel_ratio: 2.0,
            ..RenderSpec::new(OUTPUT.0, OUTPUT.1, FRAMES, 1.0 / 60.0)
        };
        let image = headless.render(&mut scene, &spec)?.image;
        let kept = spread(&image, FINE) / spread(&image, WIDE);
        assert!(kept > 0.5, "{quality:?} keeps {kept} of the fine stripes");
    }
    Ok(())
}
