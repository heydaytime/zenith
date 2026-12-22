use crate::encode::{self, Format, Image};
use crate::raster::{encode_srgb, srgb_to_linear_lut};
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use std::path::Path;

const SUN_LONGITUDE: f64 = 20.0;
const SUN_LATITUDE: f64 = 15.0;
const WATER_TINT: [f32; 3] = [0.7, 0.85, 1.25];
const WATER_PANEL: [f32; 3] = [0.08, 0.2, 0.55];
const DAY_COAST: [u8; 3] = [255, 0, 0];
const NIGHT_COAST: [u8; 3] = [0, 255, 255];

pub struct Inputs<'a> {
    pub day: &'a Path,
    pub night: &'a Path,
    pub clouds: &'a Path,
    pub surface: &'a Path,
}

fn load(path: &Path, channels: usize) -> Result<(usize, usize, Vec<u8>)> {
    let image = image::ImageReader::open(path)
        .with_context(|| format!("opening {}", path.display()))?
        .with_guessed_format()
        .with_context(|| format!("sniffing {}", path.display()))?
        .decode()
        .with_context(|| format!("decoding {}", path.display()))?;
    let (width, height) = (image.width() as usize, image.height() as usize);
    let bytes = match channels {
        1 => image.into_luma8().into_raw(),
        _ => image.into_rgb8().into_raw(),
    };
    Ok((width, height, bytes))
}

fn unit_vector(longitude: f64, latitude: f64) -> [f64; 3] {
    let (lon, lat) = (longitude.to_radians(), latitude.to_radians());
    [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn tangent_normal(red: u8, green: u8) -> [f64; 3] {
    let x = f64::from(red) / 255.0 * 2.0 - 1.0;
    let y = f64::from(green) / 255.0 * 2.0 - 1.0;
    [x, y, (1.0 - x * x - y * y).max(0.0).sqrt()]
}

pub fn write(inputs: &Inputs, out: &Path) -> Result<()> {
    let (width, height, day) = load(inputs.day, 3)?;
    let (night_width, night_height, night) = load(inputs.night, 3)?;
    let (cloud_width, cloud_height, clouds) = load(inputs.clouds, 1)?;
    let (surface_width, surface_height, surface) = load(inputs.surface, 3)?;
    for (name, w, h) in [
        ("night", night_width, night_height),
        ("clouds", cloud_width, cloud_height),
        ("surface", surface_width, surface_height),
    ] {
        if (w, h) != (width, height) {
            bail!("{name} is {w}x{h}, day is {width}x{height}");
        }
    }
    let lut = srgb_to_linear_lut();
    let sun = unit_vector(SUN_LONGITUDE, SUN_LATITUDE);
    let relief_light = {
        let length = 3.0f64.sqrt();
        [-1.0 / length, 1.0 / length, 1.0 / length]
    };
    let water = |index: usize| surface[index * 3 + 2] >= 128;
    let coast = |x: usize, y: usize| {
        let here = water(y * width + x);
        let right = water(y * width + (x + 1) % width);
        let below = water((y + 1).min(height - 1) * width + x);
        here != right || here != below
    };
    let canvas_width = width * 2;
    let mut canvas = vec![0u8; canvas_width * height * 2 * 3];
    canvas
        .par_chunks_mut(canvas_width * 3)
        .enumerate()
        .for_each(|(canvas_y, row)| {
            let bottom = canvas_y >= height;
            let y = canvas_y % height;
            let latitude = 90.0 - (y as f64 + 0.5) / height as f64 * 180.0;
            for canvas_x in 0..canvas_width {
                let right = canvas_x >= width;
                let x = canvas_x % width;
                let index = y * width + x;
                let longitude = (x as f64 + 0.5) / width as f64 * 360.0 - 180.0;
                let n = tangent_normal(surface[index * 3], surface[index * 3 + 1]);
                let wet = f64::from(surface[index * 3 + 2]) / 255.0;
                let pixel: [u8; 3] = match (bottom, right) {
                    (false, false) => {
                        let up = unit_vector(longitude, latitude);
                        let (lon, lat) = (longitude.to_radians(), latitude.to_radians());
                        let east = [-lon.sin(), lon.cos(), 0.0];
                        let north = [-lat.sin() * lon.cos(), -lat.sin() * lon.sin(), lat.cos()];
                        let world = [
                            n[0] * east[0] + n[1] * north[0] + n[2] * up[0],
                            n[0] * east[1] + n[1] * north[1] + n[2] * up[1],
                            n[0] * east[2] + n[1] * north[2] + n[2] * up[2],
                        ];
                        let facing = dot(up, sun);
                        let ground = dot(world, sun).max(0.0) * smoothstep(-0.02, 0.05, facing);
                        let sky = facing.max(0.0);
                        let cover = f64::from(clouds[index]) / 255.0;
                        let darkness = 1.0 - smoothstep(-0.08, 0.08, facing);
                        let mut rgb = [0u8; 3];
                        for (channel, value) in rgb.iter_mut().enumerate() {
                            let albedo = f64::from(lut[usize::from(day[index * 3 + channel])])
                                * (1.0 + (f64::from(WATER_TINT[channel]) - 1.0) * wet);
                            let lit = albedo * ground * (1.0 - cover) + 0.9 * sky * cover;
                            let lights = f64::from(lut[usize::from(night[index * 3 + channel])])
                                * darkness
                                * (1.0 - 0.6 * cover);
                            *value = encode_srgb((lit + lights) as f32);
                        }
                        rgb
                    }
                    (false, true) => {
                        if coast(x, y) {
                            DAY_COAST
                        } else {
                            [day[index * 3], day[index * 3 + 1], day[index * 3 + 2]]
                        }
                    }
                    (true, false) => {
                        let shade = dot(n, relief_light).max(0.0);
                        let mut rgb = [0u8; 3];
                        for (channel, value) in rgb.iter_mut().enumerate() {
                            let land = shade * 0.8;
                            let mixed = land + (f64::from(WATER_PANEL[channel]) - land) * wet;
                            *value = encode_srgb(mixed as f32);
                        }
                        rgb
                    }
                    (true, true) => {
                        if coast(x, y) {
                            NIGHT_COAST
                        } else {
                            [night[index * 3], night[index * 3 + 1], night[index * 3 + 2]]
                        }
                    }
                };
                row[canvas_x * 3..canvas_x * 3 + 3].copy_from_slice(&pixel);
            }
        });
    let bytes = encode::encode(
        &Image {
            width: canvas_width,
            height: height * 2,
            channels: 3,
            bytes: &canvas,
        },
        Format::Png,
    )?;
    encode::write_atomic(out, &bytes)
}
