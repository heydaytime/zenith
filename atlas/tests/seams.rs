#![cfg(not(target_arch = "wasm32"))]

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::error::Error;

use glam::Vec2;
use zenith_atlas::{AtlasScene, TILE_ROOT, uv_from_lon_lat};
use zenith_core::assets::ImageMime;
use zenith_core::scene::Scene;
use zenith_headless::{Headless, RenderSpec, RgbaImage, decode_image, default_asset_root};
use zenith_stream::TileId;

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
const FINEST: u32 = 3;
const TILE: i64 = 900;

fn decode(value: u8) -> f64 {
    let c = f64::from(value) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn encode(linear: f64) -> f64 {
    let c = linear.clamp(0.0, 1.0);
    255.0
        * if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
}

struct Source {
    tiles: HashMap<(i64, i64), RgbaImage>,
    cols: i64,
    rows: i64,
}

impl Source {
    fn new() -> Self {
        Self {
            tiles: HashMap::new(),
            cols: 96,
            rows: 48,
        }
    }

    fn texel(&mut self, x: i64, y: i64) -> Result<[f64; 3], Box<dyn Error>> {
        let width = self.cols * TILE;
        let x = x.rem_euclid(width);
        let y = y.clamp(0, self.rows * TILE - 1);
        let key = (x / TILE, y / TILE);
        let image = match self.tiles.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let path = default_asset_root()
                    .join(TILE_ROOT)
                    .join(format!("86400/{}-{}.webp", key.1, key.0));
                entry.insert(decode_image(&std::fs::read(path)?, ImageMime::Webp)?)
            }
        };
        let pixel = image.pixel((x % TILE) as u32, (y % TILE) as u32);
        Ok([decode(pixel[0]), decode(pixel[1]), decode(pixel[2])])
    }

    fn bilinear(&mut self, u: f64, v: f64) -> Result<[f64; 3], Box<dyn Error>> {
        let x = u * (self.cols * TILE) as f64 - 0.5;
        let y = v * (self.rows * TILE) as f64 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let mut sum = [0.0; 3];
        for (dx, dy, weight) in [
            (0, 0, (1.0 - fx) * (1.0 - fy)),
            (1, 0, fx * (1.0 - fy)),
            (0, 1, (1.0 - fx) * fy),
            (1, 1, fx * fy),
        ] {
            let texel = self.texel(x0 + dx, y0 + dy)?;
            for channel in 0..3 {
                sum[channel] += texel[channel] * weight;
            }
        }
        Ok(sum.map(encode))
    }
}

#[derive(Debug, Default)]
struct Errors {
    max: f64,
    mean: f64,
    seam_max: f64,
    seam_pixels: u32,
}

fn compare_with_reference(
    lon: f32,
    lat: f32,
    density: f64,
) -> Result<(Errors, RgbaImage), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = AtlasScene::new(&mut headless.init())?;
    let zoom = (86400.0 / (f64::from(WIDTH) * density)).log2();
    scene.command("view", &[lon, lat, zoom as f32])?;
    let rendered = headless.render(&mut scene, &RenderSpec::new(WIDTH, HEIGHT, 60, 1.0 / 60.0))?;
    let center = uv_from_lon_lat(f64::from(lon), f64::from(lat));
    let corner = TileId::new(
        FINEST,
        ((center.x * 96.0).round() as u32) % 96,
        (center.y * 48.0).round() as u32,
    );
    for (dx, dy) in [(0, 0), (95, 0), (0, 47), (95, 47)] {
        let tile = TileId::new(FINEST, (corner.x + dx) % 96, (corner.y + dy) % 48);
        assert_eq!(
            scene.vt().resolved(tile).map(|(level, _)| level),
            Some(FINEST),
            "{tile:?} is not resident at the finest level"
        );
    }
    let mut source = Source::new();
    let mut errors = Errors::default();
    let mut total = 0.0;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let uv = scene.uv_at(Vec2::new(x as f32, y as f32));
            let expected = source.bilinear(uv.x, uv.y)?;
            let actual = rendered.image.pixel(x, y);
            let error = (0..3)
                .map(|channel| (f64::from(actual[channel]) - expected[channel]).abs())
                .fold(0.0, f64::max);
            total += error;
            errors.max = errors.max.max(error);
            let texel = uv * glam::DVec2::new(86400.0, 43200.0);
            let near_x = (texel.x - (texel.x / TILE as f64).round() * TILE as f64).abs() < 2.0;
            let near_y = (texel.y - (texel.y / TILE as f64).round() * TILE as f64).abs() < 2.0;
            if near_x || near_y {
                errors.seam_max = errors.seam_max.max(error);
                errors.seam_pixels += 1;
            }
        }
    }
    errors.mean = total / f64::from(WIDTH * HEIGHT);
    Ok((errors, rendered.image))
}

fn assert_seamless(name: &str, lon: f32, lat: f32, density: f64) -> Result<(), Box<dyn Error>> {
    let (errors, image) = compare_with_reference(lon, lat, density)?;
    let directory = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    image.save_png(&directory.join(format!("seam-{name}.png")))?;
    assert!(
        errors.seam_pixels > 0,
        "{name}: the view crosses no tile edge"
    );
    assert!(
        errors.seam_max <= 2.0 && errors.max <= 2.0 && errors.mean <= 0.4,
        "{name}: {errors:?}"
    );
    Ok(())
}

#[test]
fn tile_corners_match_a_cpu_reference_at_one_to_one() -> Result<(), Box<dyn Error>> {
    assert_seamless("one-to-one", 0.0, 15.0, 0.9)
}

#[test]
fn tile_corners_match_a_cpu_reference_magnified() -> Result<(), Box<dyn Error>> {
    assert_seamless("magnified", 0.0, 15.0, 0.25)
}

#[test]
fn the_antimeridian_matches_a_cpu_reference() -> Result<(), Box<dyn Error>> {
    assert_seamless("antimeridian", -180.0, -30.0, 0.3)
}
