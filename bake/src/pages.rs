use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail, ensure};
use intel_tex_2::{RgbaSurface, bc7};
use ktx2::dfd::{Basic, Block};
use rayon::prelude::*;

use crate::encode::write_atomic;

const TILE: usize = 900;
const BORDER: usize = 4;
const PAGE: usize = TILE + 2 * BORDER;
const MIPS: usize = 3;
const ZSTD_LEVEL: i32 = 19;
const COARSE_COLS: usize = 12;
const KTX2_MAGIC: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];
const HEADER_BYTES: usize = 80;
const LEVEL_INDEX_BYTES: usize = 24;
const CROP: usize = 256;
const ASTC_HEADER: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Codec {
    Bc7,
    Astc,
    Etc2,
}

impl Codec {
    const ALL: [Self; 3] = [Self::Bc7, Self::Astc, Self::Etc2];

    fn name(self) -> &'static str {
        match self {
            Self::Bc7 => "bc7",
            Self::Astc => "astc",
            Self::Etc2 => "etc2",
        }
    }

    fn format(self) -> ktx2::Format {
        match self {
            Self::Bc7 => ktx2::Format::BC7_SRGB_BLOCK,
            Self::Astc => ktx2::Format::ASTC_4x4_SRGB_BLOCK,
            Self::Etc2 => ktx2::Format::ETC2_R8G8B8_SRGB_BLOCK,
        }
    }

    fn encode(self, surface: &RgbaSurface, work: &Path) -> Result<Vec<u8>> {
        Ok(match self {
            Self::Bc7 => bc7::compress_blocks(&bc7::opaque_slow_settings(), surface),
            Self::Astc => astcenc(surface, work)?,
            Self::Etc2 => etcpak(surface),
        })
    }

    fn decode(self, blocks: &[u8], width: usize, height: usize) -> Result<Vec<u32>> {
        let mut pixels = vec![0_u32; width * height];
        let decoded = match self {
            Self::Bc7 => texture2ddecoder::decode_bc7(blocks, width, height, &mut pixels),
            Self::Astc => texture2ddecoder::decode_astc(blocks, width, height, 4, 4, &mut pixels),
            Self::Etc2 => texture2ddecoder::decode_etc2_rgb(blocks, width, height, &mut pixels),
        };
        decoded.map_err(|error| anyhow::anyhow!("decoding {}: {error}", self.name()))?;
        Ok(pixels)
    }
}

fn etcpak(surface: &RgbaSurface) -> Vec<u8> {
    let bgra: Vec<u8> = surface
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|[r, g, b, a]| [*b, *g, *r, *a])
        .collect();
    ctt_etcpak::etc2_rgb::compress_blocks(
        &ctt_etcpak::Surface::new(&bgra, surface.width, surface.height),
        false,
    )
}

fn astcenc(surface: &RgbaSurface, work: &Path) -> Result<Vec<u8>> {
    let input = work.with_extension("png");
    let output = work.with_extension("astc");
    image::RgbaImage::from_raw(surface.width, surface.height, surface.data.to_vec())
        .context("an ASTC input surface has the wrong length")?
        .save(&input)
        .with_context(|| format!("writing {}", input.display()))?;
    let status = std::process::Command::new(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.tools/bin/astcenc"),
    )
    .arg("-cs")
    .arg(&input)
    .arg(&output)
    .args(["4x4", "-medium", "-j", "1", "-silent"])
    .status()
    .context("running astcenc; fetch it into .tools/bin")?;
    ensure!(status.success(), "astcenc exited with {status}");
    let file = fs::read(&output)?;
    fs::remove_file(&input)?;
    fs::remove_file(&output)?;
    ensure!(
        file.len() > ASTC_HEADER && file[..4] == [0x13, 0xAB, 0xA1, 0x5C],
        "astcenc wrote no ASTC file"
    );
    Ok(file[ASTC_HEADER..].to_vec())
}

#[derive(Clone, Copy, Debug)]
struct Region {
    level_width: usize,
    row: usize,
    col: usize,
    rows: usize,
    cols: usize,
}

impl Region {
    fn parse(arguments: &[String]) -> Result<Self> {
        let numbers = arguments
            .iter()
            .map(|argument| {
                argument
                    .parse::<usize>()
                    .with_context(|| format!("{argument} is not a whole number"))
            })
            .collect::<Result<Vec<_>>>()?;
        let region = match numbers.as_slice() {
            [] => Self {
                level_width: 86_400,
                row: 10,
                col: 48,
                rows: 4,
                cols: 4,
            },
            [level_width, row, col, rows, cols] => Self {
                level_width: *level_width,
                row: *row,
                col: *col,
                rows: *rows,
                cols: *cols,
            },
            _ => bail!("usage: zenith-bake pages [level-width row col rows cols]"),
        };
        let level_cols = region.level_cols();
        ensure!(
            region.level_width % (COARSE_COLS * TILE) == 0
                && (region.level_width / (COARSE_COLS * TILE)).is_power_of_two(),
            "level width {} is not a level of the pyramid",
            region.level_width
        );
        ensure!(
            region.rows > 0
                && region.cols > 0
                && region.row + region.rows <= level_cols / 2
                && region.col + region.cols <= level_cols,
            "the region leaves the {level_cols}x{} tile grid",
            level_cols / 2
        );
        Ok(region)
    }

    fn level_cols(self) -> usize {
        self.level_width / TILE
    }

    fn tiles(self) -> Vec<(usize, usize)> {
        (self.row..self.row + self.rows)
            .flat_map(|row| (self.col..self.col + self.cols).map(move |col| (row, col)))
            .collect()
    }
}

struct Tiles<'a> {
    root: &'a Path,
    region: Region,
    decoded: HashMap<(usize, usize), image::RgbaImage>,
}

impl Tiles<'_> {
    fn path(&self, row: usize, col: usize) -> PathBuf {
        self.root
            .join(self.region.level_width.to_string())
            .join(format!("{row}-{col}.webp"))
    }

    fn texel(&mut self, x: isize, y: isize) -> Result<[u8; 4]> {
        let cols = self.region.level_cols();
        let width = (cols * TILE).cast_signed();
        let height = (cols / 2 * TILE).cast_signed();
        let x = x.rem_euclid(width).cast_unsigned();
        let y = y.clamp(0, height - 1).cast_unsigned();
        let key = (y / TILE, x / TILE);
        if !self.decoded.contains_key(&key) {
            let path = self.path(key.0, key.1);
            let bytes = fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::WebP)
                .with_context(|| format!("decoding {}", path.display()))?
                .to_rgba8();
            ensure!(
                image.dimensions() == (900, 900),
                "{} is not 900x900",
                path.display()
            );
            self.decoded.insert(key, image);
        }
        let image = self
            .decoded
            .get(&key)
            .context("a decoded tile vanished from the cache")?;
        let pixel = image.get_pixel((x % TILE) as u32, (y % TILE) as u32);
        Ok([pixel[0], pixel[1], pixel[2], 255])
    }
}

struct Mip {
    size: usize,
    rgba: Vec<u8>,
}

fn srgb_to_linear(value: u8) -> f32 {
    let c = f32::from(value) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f32) -> u8 {
    let c = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (c.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn page_mips(tiles: &mut Tiles, row: usize, col: usize) -> Result<Vec<Mip>> {
    let mut rgba = Vec::with_capacity(PAGE * PAGE * 4);
    let origin_x = (col * TILE).cast_signed() - BORDER.cast_signed();
    let origin_y = (row * TILE).cast_signed() - BORDER.cast_signed();
    for y in 0..PAGE.cast_signed() {
        for x in 0..PAGE.cast_signed() {
            rgba.extend_from_slice(&tiles.texel(origin_x + x, origin_y + y)?);
        }
    }
    let lut: Vec<f32> = (0..=255_u8).map(srgb_to_linear).collect();
    let mut mips = vec![Mip { size: PAGE, rgba }];
    for _ in 1..MIPS {
        let previous = mips.last().context("no mip to halve")?;
        let size = previous.size / 2;
        let mut rgba = Vec::with_capacity(size * size * 4);
        for y in 0..size {
            for x in 0..size {
                for channel in 0..4 {
                    let at = |dx: usize, dy: usize| {
                        let index = ((2 * y + dy) * previous.size + 2 * x + dx) * 4 + channel;
                        lut[usize::from(previous.rgba[index])]
                    };
                    let mean = (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4.0;
                    rgba.push(if channel == 3 {
                        255
                    } else {
                        linear_to_srgb(mean)
                    });
                }
            }
        }
        mips.push(Mip { size, rgba });
    }
    Ok(mips)
}

fn padded(mip: &Mip) -> (usize, Vec<u8>) {
    let size = mip.size.div_ceil(4) * 4;
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        let source_row = y.min(mip.size - 1) * mip.size;
        for x in 0..size {
            let index = (source_row + x.min(mip.size - 1)) * 4;
            rgba.extend_from_slice(&mip.rgba[index..index + 4]);
        }
    }
    (size, rgba)
}

#[derive(Clone, Copy, Debug, Default)]
struct Error {
    squared: f64,
    samples: u64,
    max: u8,
}

impl Error {
    fn add(&mut self, other: Self) {
        self.squared += other.squared;
        self.samples += other.samples;
        self.max = self.max.max(other.max);
    }

    fn psnr(self) -> f64 {
        let mse = self.squared / self.samples as f64;
        10.0 * (255.0_f64 * 255.0 / mse).log10()
    }
}

fn compare(reference: &Mip, decoded: &[u32], stride: usize) -> Error {
    let mut error = Error::default();
    for y in 0..reference.size {
        for x in 0..reference.size {
            let [b, g, r, _] = decoded[y * stride + x].to_le_bytes();
            let index = (y * reference.size + x) * 4;
            for (channel, value) in [r, g, b].into_iter().enumerate() {
                let difference = reference.rgba[index + channel].abs_diff(value);
                error.squared += f64::from(difference) * f64::from(difference);
                error.max = error.max.max(difference);
            }
            error.samples += 3;
        }
    }
    error
}

fn ktx2_file(codec: Codec, levels: &[Vec<u8>]) -> Result<Vec<u8>> {
    let (basic, type_size) = Basic::from_format(codec.format())
        .map_err(|error| anyhow::anyhow!("no data format descriptor for {codec:?}: {error:?}"))?;
    let block = Block::Basic(basic).to_vec();
    let dfd_length = 4 + block.len();
    let compressed = levels
        .iter()
        .map(|level| zstd::bulk::compress(level, ZSTD_LEVEL).context("zstd compression"))
        .collect::<Result<Vec<_>>>()?;
    let dfd_offset = HEADER_BYTES + LEVEL_INDEX_BYTES * levels.len();
    let mut offsets = vec![0_usize; levels.len()];
    let mut cursor = dfd_offset + dfd_length;
    for (level, data) in compressed.iter().enumerate().rev() {
        offsets[level] = cursor;
        cursor += data.len();
    }
    let mut file = Vec::with_capacity(cursor);
    file.extend_from_slice(&KTX2_MAGIC);
    let words = [
        codec.format().value(),
        type_size,
        u32::try_from(PAGE)?,
        u32::try_from(PAGE)?,
        0,
        0,
        1,
        u32::try_from(levels.len())?,
        2,
        u32::try_from(dfd_offset)?,
        u32::try_from(dfd_length)?,
        0,
        0,
    ];
    for word in words {
        file.extend_from_slice(&word.to_le_bytes());
    }
    file.extend_from_slice(&0_u64.to_le_bytes());
    file.extend_from_slice(&0_u64.to_le_bytes());
    for (level, data) in compressed.iter().enumerate() {
        for value in [offsets[level], data.len(), levels[level].len()] {
            file.extend_from_slice(&u64::try_from(value)?.to_le_bytes());
        }
    }
    file.extend_from_slice(&u32::try_from(dfd_length)?.to_le_bytes());
    file.extend_from_slice(&block);
    for data in compressed.iter().rev() {
        file.extend_from_slice(data);
    }
    ensure!(file.len() == cursor, "KTX2 layout arithmetic is off");
    Ok(file)
}

fn verify(file: &[u8], codec: Codec, levels: &[Vec<u8>]) -> Result<()> {
    let reader = ktx2::Reader::new(file).map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let header = reader.header();
    ensure!(header.format == Some(codec.format()), "format mismatch");
    ensure!(
        header.supercompression_scheme == Some(ktx2::SupercompressionScheme::Zstandard),
        "supercompression mismatch"
    );
    ensure!(
        header.level_count as usize == levels.len(),
        "level count mismatch"
    );
    for (level, expected) in reader.levels().zip(levels) {
        let data = zstd::bulk::decompress(level.data, expected.len()).context("zstd round trip")?;
        ensure!(data == *expected, "a level does not round-trip");
    }
    Ok(())
}

struct Page {
    row: usize,
    col: usize,
    webp_bytes: usize,
    files: Vec<(Codec, usize, usize, Error, f64)>,
    crops: Vec<Vec<u8>>,
}

fn crop_rgba(rgba: &[u8], stride: usize) -> Vec<u8> {
    let start = PAGE / 2 - CROP / 2;
    let mut out = Vec::with_capacity(CROP * CROP * 4);
    for y in start..start + CROP {
        let row = (y * stride + start) * 4;
        out.extend_from_slice(&rgba[row..row + CROP * 4]);
    }
    out
}

fn bake_page(root: &Path, out: &Path, region: Region, row: usize, col: usize) -> Result<Page> {
    let mut tiles = Tiles {
        root,
        region,
        decoded: HashMap::new(),
    };
    let webp_bytes = fs::metadata(tiles.path(row, col))?.len().try_into()?;
    let mips = page_mips(&mut tiles, row, col)?;
    let mut crops = vec![crop_rgba(&mips[0].rgba, PAGE)];
    let mut files = Vec::new();
    for codec in Codec::ALL {
        let started = Instant::now();
        let mut levels = Vec::with_capacity(MIPS);
        let mut error = Error::default();
        for (level, mip) in mips.iter().enumerate() {
            let (size, rgba) = padded(mip);
            let surface = RgbaSurface {
                data: &rgba,
                width: u32::try_from(size)?,
                height: u32::try_from(size)?,
                stride: u32::try_from(size * 4)?,
            };
            let work = out.join(format!(".work-{row}-{col}-{level}"));
            let blocks = codec.encode(&surface, &work)?;
            if level == 0 {
                let decoded = codec.decode(&blocks, size, size)?;
                error.add(compare(mip, &decoded, size));
                let rgba: Vec<u8> = decoded
                    .iter()
                    .flat_map(|pixel| {
                        let [b, g, r, a] = pixel.to_le_bytes();
                        [r, g, b, a]
                    })
                    .collect();
                crops.push(crop_rgba(&rgba, size));
            }
            levels.push(blocks);
        }
        let seconds = started.elapsed().as_secs_f64();
        let file = ktx2_file(codec, &levels)?;
        verify(&file, codec, &levels)?;
        let path = out
            .join(codec.name())
            .join(region.level_width.to_string())
            .join(format!("{row}-{col}.ktx2"));
        write_atomic(&path, &file)?;
        let gpu_bytes = levels.iter().map(Vec::len).sum();
        files.push((codec, file.len(), gpu_bytes, error, seconds));
    }
    Ok(Page {
        row,
        col,
        webp_bytes,
        files,
        crops,
    })
}

fn write_crops(path: &Path, page: &Page) -> Result<()> {
    let width = CROP * page.crops.len();
    let mut image = image::RgbaImage::new(u32::try_from(width)?, u32::try_from(CROP)?);
    for (index, crop) in page.crops.iter().enumerate() {
        for y in 0..CROP {
            for x in 0..CROP {
                let at = (y * CROP + x) * 4;
                image.put_pixel(
                    u32::try_from(index * CROP + x)?,
                    u32::try_from(y)?,
                    image::Rgba([crop[at], crop[at + 1], crop[at + 2], 255]),
                );
            }
        }
    }
    image
        .save(path)
        .with_context(|| format!("writing {}", path.display()))
}

pub fn run(zenith: &Path, arguments: &[String]) -> Result<()> {
    let region = Region::parse(arguments)?;
    let root = zenith.join("assets/cache/earth-tiles");
    let out = zenith.join("assets/cache/earth-ktx2");
    for codec in Codec::ALL {
        fs::create_dir_all(out.join(codec.name()).join(region.level_width.to_string()))?;
    }
    let started = Instant::now();
    let pages = region
        .tiles()
        .into_par_iter()
        .map(|(row, col)| bake_page(&root, &out, region, row, col))
        .collect::<Result<Vec<_>>>()?;
    if let Some(page) = pages.first() {
        write_crops(&out.join("compare.png"), page)?;
    }
    let webp: usize = pages.iter().map(|page| page.webp_bytes).sum();
    let mut summary = Vec::new();
    for (index, codec) in Codec::ALL.into_iter().enumerate() {
        let mut bytes = 0;
        let mut gpu = 0;
        let mut seconds = 0.0;
        let mut error = Error::default();
        let mut worst_psnr = f64::INFINITY;
        for page in &pages {
            let (_, file, gpu_bytes, page_error, page_seconds) = page.files[index];
            bytes += file;
            gpu = gpu_bytes;
            seconds += page_seconds;
            worst_psnr = worst_psnr.min(page_error.psnr());
            error.add(page_error);
        }
        summary.push(serde_json::json!({
            "codec": codec.name(),
            "files": pages.len(),
            "bytes": bytes,
            "bytes_per_page": bytes / pages.len(),
            "gpu_bytes_per_page": gpu,
            "psnr_db": error.psnr(),
            "worst_page_psnr_db": worst_psnr,
            "max_error": error.max,
            "encode_seconds_per_page": seconds / pages.len() as f64,
        }));
        println!(
            "{:<5} {:>3} pages {:>11} bytes ({:>9} per page)  gpu {:>9} per page  psnr {:.2} dB (worst {:.2})  max error {:>3}  encode {:.2} s per page",
            codec.name(),
            pages.len(),
            bytes,
            bytes / pages.len(),
            gpu,
            error.psnr(),
            worst_psnr,
            error.max,
            seconds / pages.len() as f64,
        );
    }
    println!(
        "webp  {:>3} tiles {webp:>11} bytes ({:>9} per tile)  gpu {:>9} per page as rgba8 with mips",
        pages.len(),
        webp / pages.len(),
        (PAGE * PAGE + (PAGE / 2) * (PAGE / 2) + (PAGE / 4) * (PAGE / 4)) * 4,
    );
    let manifest = serde_json::json!({
        "level_width": region.level_width,
        "row": region.row,
        "col": region.col,
        "rows": region.rows,
        "cols": region.cols,
        "page": PAGE,
        "border": BORDER,
        "mips": MIPS,
        "zstd_level": ZSTD_LEVEL,
        "webp_bytes": webp,
        "codecs": summary,
        "pages": pages.iter().map(|page| serde_json::json!({
            "row": page.row,
            "col": page.col,
            "webp_bytes": page.webp_bytes,
            "ktx2_bytes": page.files.iter().map(|file| file.1).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    });
    let text = serde_json::to_string_pretty(&manifest)?;
    write_atomic(&out.join("manifest.json"), format!("{text}\n").as_bytes())?;
    eprintln!(
        "pages done in {:.1}s into {}",
        started.elapsed().as_secs_f64(),
        out.display()
    );
    Ok(())
}
