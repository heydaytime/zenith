use anyhow::{Context, Result, bail};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use std::fs;
use std::path::Path;

#[derive(Clone, Copy)]
pub enum Format {
    Jpeg { quality: u8 },
    Png,
}

pub struct Image<'a> {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub bytes: &'a [u8],
}

pub fn encode(image: &Image, format: Format) -> Result<Vec<u8>> {
    if image.bytes.len() != image.width * image.height * image.channels {
        bail!(
            "{}x{}x{} image has {} bytes",
            image.width,
            image.height,
            image.channels,
            image.bytes.len()
        );
    }
    match format {
        Format::Jpeg { quality } => jpeg(image, quality),
        Format::Png => png(image),
    }
}

fn jpeg(image: &Image, quality: u8) -> Result<Vec<u8>> {
    let width = u16::try_from(image.width).context("JPEG width above 65535")?;
    let height = u16::try_from(image.height).context("JPEG height above 65535")?;
    let color = match image.channels {
        1 => ColorType::Luma,
        3 => ColorType::Rgb,
        other => bail!("JPEG with {other} channels"),
    };
    let mut out = Vec::new();
    let mut encoder = Encoder::new(&mut out, quality);
    encoder.set_sampling_factor(SamplingFactor::F_1_1);
    encoder.set_optimized_huffman_tables(true);
    encoder
        .encode(image.bytes, width, height, color)
        .context("encoding JPEG")?;
    Ok(out)
}

fn png(image: &Image) -> Result<Vec<u8>> {
    let color = match image.channels {
        1 => png::ColorType::Grayscale,
        3 => png::ColorType::Rgb,
        4 => png::ColorType::Rgba,
        other => bail!("PNG with {other} channels"),
    };
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(
            &mut out,
            u32::try_from(image.width)?,
            u32::try_from(image.height)?,
        );
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::High);
        let mut writer = encoder.write_header().context("writing PNG header")?;
        writer
            .write_image_data(image.bytes)
            .context("writing PNG data")?;
        writer.finish().context("finishing PNG")?;
    }
    Ok(out)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let partial = path.with_extension("part");
    fs::write(&partial, bytes).with_context(|| format!("writing {}", partial.display()))?;
    fs::rename(&partial, path).with_context(|| format!("moving {}", path.display()))
}
