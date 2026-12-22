use std::io::Cursor;
use std::path::Path;

use crate::HeadlessError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let start = ((y * self.width + x) * 4) as usize;
        let mut rgba = [0; 4];
        rgba.copy_from_slice(&self.pixels[start..start + 4]);
        rgba
    }

    pub fn encode_png(&self) -> Result<Vec<u8>, png::EncodingError> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.pixels)?;
        writer.finish()?;
        Ok(bytes)
    }

    pub fn save_png(&self, path: &Path) -> Result<(), HeadlessError> {
        let bytes = self.encode_png().map_err(|error| HeadlessError::Encode {
            path: path.display().to_string(),
            message: error.to_string(),
        })?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| HeadlessError::io(parent, &error))?;
        }
        std::fs::write(path, bytes).map_err(|error| HeadlessError::io(path, &error))
    }

    pub fn load_png(path: &Path) -> Result<Self, HeadlessError> {
        let bytes = std::fs::read(path).map_err(|error| HeadlessError::io(path, &error))?;
        decode_png(&bytes).map_err(|message| HeadlessError::Decode {
            path: path.display().to_string(),
            message,
        })
    }
}

pub fn decode_png(bytes: &[u8]) -> Result<RgbaImage, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| "image is too large to decode".to_owned())?;
    let mut buffer = vec![0; size];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| error.to_string())?;
    buffer.truncate(info.buffer_size());
    let pixels = match info.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => buffer
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|[r, g, b]| [*r, *g, *b, 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buffer
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|[l, a]| [*l, *l, *l, *a])
            .collect(),
        png::ColorType::Grayscale => buffer.iter().flat_map(|l| [*l, *l, *l, 255]).collect(),
        png::ColorType::Indexed => return Err("palette expansion failed".to_owned()),
    };
    Ok(RgbaImage {
        width: info.width,
        height: info.height,
        pixels,
    })
}
