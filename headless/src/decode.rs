use std::io::Cursor;

use zenith_core::assets::ImageMime;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::image::{RgbaImage, decode_png};

pub fn decode_image(bytes: &[u8], mime: ImageMime) -> Result<RgbaImage, String> {
    match mime {
        ImageMime::Png => decode_png(bytes),
        ImageMime::Jpeg => decode_jpeg(bytes),
        ImageMime::Webp => decode_webp(bytes),
    }
}

fn decode_jpeg(bytes: &[u8]) -> Result<RgbaImage, String> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let pixels = decoder.decode().map_err(|error| error.to_string())?;
    let (width, height) = decoder
        .dimensions()
        .ok_or_else(|| "the JPEG has no dimensions".to_owned())?;
    let (width, height) = (width as u32, height as u32);
    if pixels.len() != (width * height * 4) as usize {
        return Err(format!(
            "the JPEG decoded to {} bytes, not {width}x{height} RGBA",
            pixels.len()
        ));
    }
    Ok(RgbaImage {
        width,
        height,
        pixels,
    })
}

fn decode_webp(bytes: &[u8]) -> Result<RgbaImage, String> {
    let mut decoder =
        image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|error| error.to_string())?;
    let (width, height) = decoder.dimensions();
    let size = decoder
        .output_buffer_size()
        .ok_or_else(|| "the WebP is too large to decode".to_owned())?;
    let mut buffer = vec![0; size];
    decoder
        .read_image(&mut buffer)
        .map_err(|error| error.to_string())?;
    let pixels = if decoder.has_alpha() {
        buffer
    } else {
        buffer
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|[r, g, b]| [*r, *g, *b, 255])
            .collect()
    };
    Ok(RgbaImage {
        width,
        height,
        pixels,
    })
}
