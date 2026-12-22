#![forbid(unsafe_code)]

mod check;
mod encode;
mod mask;
mod pages;
mod raster;
mod relief;
mod source;

use anyhow::{Context, Result, bail};
use encode::{Format, Image};
use raster::{Raster, encode_srgb, encode_unit, srgb_to_linear_lut, unit_lut};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

const SIZES: [(&str, usize); 2] = [("8k", 8192), ("2k", 2048)];
const PHOTO: Format = Format::Jpeg { quality: 90 };
const DATA: Format = Format::Png;

struct Written {
    file: String,
    width: usize,
    height: usize,
    bytes: usize,
    sha256: String,
}

struct Baker {
    out: PathBuf,
    written: Vec<Written>,
}

impl Baker {
    fn emit(&mut self, name: &str, size: &str, image: &Image, format: Format) -> Result<PathBuf> {
        let extension = match format {
            Format::Jpeg { .. } => "jpg",
            Format::Png => "png",
        };
        let file = format!("{name}-{size}.{extension}");
        let bytes = encode::encode(image, format).with_context(|| format!("encoding {file}"))?;
        let path = self.out.join(&file);
        encode::write_atomic(&path, &bytes)?;
        eprintln!(
            "  {file}: {}x{}, {} bytes",
            image.width,
            image.height,
            bytes.len()
        );
        self.written.push(Written {
            file,
            width: image.width,
            height: image.height,
            bytes: bytes.len(),
            sha256: source::hex(&Sha256::digest(&bytes)),
        });
        Ok(path)
    }

    fn emit_sizes(
        &mut self,
        name: &str,
        full: &Raster,
        format: Format,
        pack: &dyn Fn(&Raster) -> Vec<u8>,
    ) -> Result<()> {
        let mut current: Option<Raster> = None;
        for (label, width) in SIZES {
            let height = width / 2;
            let base = current.as_ref().unwrap_or(full);
            let resized = if (base.width, base.height) == (width, height) {
                base.clone()
            } else {
                base.resized(width, height)
            };
            let bytes = pack(&resized);
            self.emit(
                name,
                label,
                &Image {
                    width,
                    height,
                    channels: bytes.len() / (width * height),
                    bytes: &bytes,
                },
                format,
            )?;
            current = Some(resized);
        }
        Ok(())
    }
}

fn decode(path: &Path) -> Result<image::DynamicImage> {
    let mut reader = image::ImageReader::open(path)
        .with_context(|| format!("opening {}", path.display()))?
        .with_guessed_format()
        .with_context(|| format!("sniffing {}", path.display()))?;
    reader.no_limits();
    reader
        .decode()
        .with_context(|| format!("decoding {}", path.display()))
}

fn expect_size(name: &str, image: &image::DynamicImage, width: usize, height: usize) -> Result<()> {
    let actual = (image.width() as usize, image.height() as usize);
    if actual != (width, height) {
        bail!(
            "{name} is {}x{}, expected {width}x{height}",
            actual.0,
            actual.1
        );
    }
    Ok(())
}

fn day_mosaic(zenith: &Path) -> Result<(usize, usize, Vec<u8>)> {
    use source::{DAY_TILE_COLS, DAY_TILE_PX, DAY_TILE_ROWS};
    let directory = zenith.join(source::DAY_TILES);
    let tiles: Vec<(usize, usize, PathBuf)> = (0..DAY_TILE_ROWS)
        .flat_map(|row| (0..DAY_TILE_COLS).map(move |col| (row, col)))
        .map(|(row, col)| (row, col, directory.join(format!("{row}-{col}.webp"))))
        .collect();
    let contents = tiles
        .iter()
        .map(|(_, _, path)| fs::read(path).with_context(|| format!("reading {}", path.display())))
        .collect::<Result<Vec<Vec<u8>>>>()?;
    let mut hasher = Sha256::new();
    for bytes in &contents {
        hasher.update(bytes);
    }
    let digest = source::hex(&hasher.finalize());
    if digest != source::DAY_TILES_SHA256 {
        bail!(
            "{} tiles have SHA-256 {digest}, expected {}",
            directory.display(),
            source::DAY_TILES_SHA256
        );
    }
    let width = DAY_TILE_COLS * DAY_TILE_PX;
    let height = DAY_TILE_ROWS * DAY_TILE_PX;
    let decoded = tiles
        .par_iter()
        .zip(contents.par_iter())
        .map(|((row, col, path), bytes)| {
            let image = image::load_from_memory_with_format(bytes, image::ImageFormat::WebP)
                .with_context(|| format!("decoding {}", path.display()))?;
            expect_size(
                &path.display().to_string(),
                &image,
                DAY_TILE_PX,
                DAY_TILE_PX,
            )?;
            Ok((*row, *col, image.into_rgb8().into_raw()))
        })
        .collect::<Result<Vec<_>>>()?;
    let mut mosaic = vec![0u8; width * height * 3];
    for (row, col, pixels) in decoded {
        for line in 0..DAY_TILE_PX {
            let target = ((row * DAY_TILE_PX + line) * width + col * DAY_TILE_PX) * 3;
            let source = line * DAY_TILE_PX * 3;
            mosaic[target..target + DAY_TILE_PX * 3]
                .copy_from_slice(&pixels[source..source + DAY_TILE_PX * 3]);
        }
    }
    Ok((width, height, mosaic))
}

fn run() -> Result<()> {
    let bake = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let zenith = bake
        .parent()
        .context("the bake crate has no parent directory")?;
    let sources = zenith.join("assets/cache/source");
    let out = zenith.join("assets/cache/earth");
    fs::create_dir_all(&sources).with_context(|| format!("creating {}", sources.display()))?;
    if out.exists() {
        fs::remove_dir_all(&out).with_context(|| format!("clearing {}", out.display()))?;
    }
    fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
    let started = Instant::now();
    for entry in source::ALL {
        source::ensure(entry, &sources)?;
    }
    let at = |entry: &source::Source| sources.join(entry.file);
    let srgb = srgb_to_linear_lut();
    let unit = unit_lut();
    let mut baker = Baker {
        out: out.clone(),
        written: Vec::new(),
    };

    eprintln!("day");
    {
        let (width, height, mosaic) = day_mosaic(zenith)?;
        let full = Raster::from_bytes(width, height, 3, &mosaic, &srgb);
        drop(mosaic);
        baker.emit_sizes("day", &full, PHOTO, &|raster| raster.to_bytes(encode_srgb))?;
    }

    eprintln!("night");
    {
        let image = decode(&at(&source::NIGHT))?;
        expect_size("night", &image, 13_500, 6_750)?;
        let full = Raster::from_bytes(13_500, 6_750, 3, &image.into_rgb8().into_raw(), &srgb);
        baker.emit_sizes("night", &full, PHOTO, &|raster| {
            raster.to_bytes(encode_srgb)
        })?;
    }

    eprintln!("clouds");
    {
        let image = decode(&at(&source::CLOUDS))?;
        expect_size("clouds", &image, 8_192, 4_096)?;
        let full = Raster::from_bytes(8_192, 4_096, 1, &image.into_luma8().into_raw(), &unit);
        baker.emit_sizes("clouds", &full, PHOTO, &|raster| {
            raster.to_bytes(encode_unit)
        })?;
    }

    let (width, height) = (21_600, 10_800);
    eprintln!("water mask");
    let water = {
        let land = mask::rasterize(
            &mask::read_rings(&at(&source::LAND), mask::every_feature)?,
            width,
            height,
        );
        let shelves = mask::rasterize(
            &mask::read_rings(&at(&source::ICE_SHELVES), mask::every_feature)?,
            width,
            height,
        );
        let lakes = mask::rasterize(
            &mask::read_rings(&at(&source::LAKES), mask::large_lake)?,
            width,
            height,
        );
        land.par_iter()
            .zip(shelves.par_iter())
            .zip(lakes.par_iter())
            .map(|((&land, &shelf), &lake)| u8::from((land | shelf) == 0 || lake != 0))
            .collect::<Vec<u8>>()
    };

    eprintln!("surface");
    {
        let image = decode(&at(&source::ELEVATION))?;
        expect_size("elevation", &image, width, height)?;
        let heights = relief::heights(&image.into_luma8().into_raw(), width, height);
        let normals = relief::normals(&heights, &water);
        drop(heights);
        let mut full = Raster::new(width, height, 3);
        full.data
            .par_chunks_mut(3)
            .zip(normals.data.par_chunks(2))
            .zip(water.par_iter())
            .for_each(|((texel, normal), &wet)| {
                texel[0] = normal[0];
                texel[1] = normal[1];
                texel[2] = f32::from(wet);
            });
        drop(normals);
        baker.emit_sizes("surface", &full, DATA, &|raster| {
            raster
                .data
                .par_chunks(3)
                .flat_map_iter(|texel| {
                    [
                        relief::encode_signed(texel[0]),
                        relief::encode_signed(texel[1]),
                        encode_unit(texel[2]),
                    ]
                })
                .collect()
        })?;
    }

    eprintln!("bathymetry");
    {
        let image = decode(&at(&source::BATHYMETRY))?;
        expect_size("bathymetry", &image, width, height)?;
        let levels = image.into_luma8().into_raw();
        let mut full = Raster::new(width, height, 1);
        full.data
            .par_iter_mut()
            .zip(levels.par_iter())
            .zip(water.par_iter())
            .for_each(|((depth, &level), &wet)| {
                *depth = f32::from(wet) * f32::from(255 - level) / 255.0;
            });
        baker.emit_sizes("bathymetry", &full, DATA, &|raster| {
            raster.to_bytes(encode_unit)
        })?;
    }
    drop(water);

    eprintln!("check");
    check::write(
        &check::Inputs {
            day: &out.join("day-2k.jpg"),
            night: &out.join("night-2k.jpg"),
            clouds: &out.join("clouds-2k.jpg"),
            surface: &out.join("surface-2k.png"),
        },
        &out.join("check.png"),
    )?;

    let manifest = serde_json::json!({
        "exaggeration": relief::EXAGGERATION,
        "files": baker.written.iter().map(|written| serde_json::json!({
            "file": written.file,
            "width": written.width,
            "height": written.height,
            "bytes": written.bytes,
            "sha256": written.sha256,
        })).collect::<Vec<_>>(),
    });
    let text = serde_json::to_string_pretty(&manifest).context("serializing the manifest")?;
    encode::write_atomic(&out.join("manifest.json"), format!("{text}\n").as_bytes())?;
    for written in &baker.written {
        println!(
            "{:<20} {:>5}x{:<5} {:>10} bytes  {}",
            written.file, written.width, written.height, written.bytes, written.sha256
        );
    }
    eprintln!("done in {:.1}s", started.elapsed().as_secs_f64());
    Ok(())
}

fn pages(arguments: &[String]) -> Result<()> {
    let bake = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let zenith = bake
        .parent()
        .context("the bake crate has no parent directory")?;
    pages::run(zenith, arguments)
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = match arguments.split_first() {
        None => run(),
        Some((command, rest)) if command == "pages" => pages(rest),
        Some((command, _)) => Err(anyhow::anyhow!(
            "unknown command {command}; run with no arguments for the Earth set, or pages [level-width row col rows cols]"
        )),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("zenith-bake failed: {error:#}");
            ExitCode::FAILURE
        }
    }
}
