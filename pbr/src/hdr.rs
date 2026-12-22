use std::f32::consts::{PI, TAU};
use std::ops::Range;

use zenith_core::glam::Vec3;

const SIGNATURES: [&[u8]; 2] = [b"#?RADIANCE", b"#?RGBE"];
const RGBE_FORMAT: &str = "32-bit_rle_rgbe";
const MAX_SIDE: u32 = 32_768;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HdrError {
    #[error("not a Radiance HDR file: {0}")]
    Header(&'static str),
    #[error("unsupported Radiance pixel format `{0}`; only 32-bit_rle_rgbe is read")]
    Format(String),
    #[error("unsupported Radiance orientation `{0}`; only `-Y <height> +X <width>` is read")]
    Orientation(String),
    #[error("scanline {row} is corrupt: {reason}")]
    Scanline { row: u32, reason: &'static str },
    #[error("the file ends inside scanline {row}")]
    Truncated { row: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HdrDecoder {
    width: u32,
    height: u32,
    row: u32,
    offset: usize,
    rgbe: Vec<u8>,
}

fn header_line(bytes: &[u8], offset: &mut usize) -> Result<String, HdrError> {
    let rest = bytes
        .get(*offset..)
        .ok_or(HdrError::Header("the header is truncated"))?;
    let end = rest
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or(HdrError::Header("the header is truncated"))?;
    *offset += end + 1;
    Ok(String::from_utf8_lossy(&rest[..end]).trim_end().to_owned())
}

fn parse_resolution(line: &str) -> Result<(u32, u32), HdrError> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    let orientation = || HdrError::Orientation(line.to_owned());
    match parts.as_slice() {
        ["-Y", height, "+X", width] => {
            let height: u32 = height.parse().map_err(|_| orientation())?;
            let width: u32 = width.parse().map_err(|_| orientation())?;
            if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
                return Err(orientation());
            }
            Ok((width, height))
        }
        _ => Err(orientation()),
    }
}

impl HdrDecoder {
    pub fn new(bytes: &[u8]) -> Result<Self, HdrError> {
        let mut offset = 0;
        let first = header_line(bytes, &mut offset)?;
        if !SIGNATURES.contains(&first.as_bytes()) {
            return Err(HdrError::Header("the file does not start with #?RADIANCE"));
        }
        loop {
            let line = header_line(bytes, &mut offset)?;
            if line.is_empty() {
                break;
            }
            if let Some(format) = line.strip_prefix("FORMAT=")
                && format != RGBE_FORMAT
            {
                return Err(HdrError::Format(format.to_owned()));
            }
        }
        let (width, height) = parse_resolution(&header_line(bytes, &mut offset)?)?;
        Ok(Self {
            width,
            height,
            row: 0,
            offset,
            rgbe: vec![0; width as usize * height as usize * 4],
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn rows_done(&self) -> u32 {
        self.row
    }

    pub fn finished(&self) -> bool {
        self.row == self.height
    }

    pub fn rgbe(&self) -> &[u8] {
        &self.rgbe
    }

    pub fn rows(&self, rows: Range<u32>) -> &[u8] {
        let row_bytes = self.width as usize * 4;
        &self.rgbe[rows.start as usize * row_bytes..rows.end as usize * row_bytes]
    }

    pub fn decode_rows(&mut self, bytes: &[u8], budget: u32) -> Result<Range<u32>, HdrError> {
        let start = self.row;
        let end = (start + budget).min(self.height);
        let row_bytes = self.width as usize * 4;
        for row in start..end {
            let line = row as usize * row_bytes;
            let out = &mut self.rgbe[line..line + row_bytes];
            self.offset = scanline(bytes, self.offset, self.width, row, out)?;
            self.row = row + 1;
        }
        Ok(start..end)
    }

    pub fn into_image(self) -> HdrImage {
        HdrImage {
            width: self.width,
            height: self.height,
            rgbe: self.rgbe,
        }
    }
}

fn byte(bytes: &[u8], offset: &mut usize, row: u32) -> Result<u8, HdrError> {
    let value = *bytes.get(*offset).ok_or(HdrError::Truncated { row })?;
    *offset += 1;
    Ok(value)
}

fn scanline(
    bytes: &[u8],
    offset: usize,
    width: u32,
    row: u32,
    out: &mut [u8],
) -> Result<usize, HdrError> {
    let head = bytes
        .get(offset..offset + 4)
        .ok_or(HdrError::Truncated { row })?;
    let run_length = (8..=0x7fff).contains(&width)
        && head[0] == 2
        && head[1] == 2
        && head[2] & 0x80 == 0
        && (u32::from(head[2]) << 8 | u32::from(head[3])) == width;
    if run_length {
        return run_length_scanline(bytes, offset + 4, width, row, out);
    }
    if head[0] == 1 && head[1] == 1 && head[2] == 1 {
        return Err(HdrError::Scanline {
            row,
            reason: "old-style run-length encoding is not supported",
        });
    }
    let end = offset + out.len();
    let flat = bytes.get(offset..end).ok_or(HdrError::Truncated { row })?;
    out.copy_from_slice(flat);
    Ok(end)
}

fn run_length_scanline(
    bytes: &[u8],
    offset: usize,
    width: u32,
    row: u32,
    out: &mut [u8],
) -> Result<usize, HdrError> {
    let width = width as usize;
    let mut offset = offset;
    for channel in 0..4 {
        let mut x = 0;
        while x < width {
            let count = byte(bytes, &mut offset, row)?;
            if count > 128 {
                let run = usize::from(count - 128);
                let value = byte(bytes, &mut offset, row)?;
                if x + run > width {
                    return Err(HdrError::Scanline {
                        row,
                        reason: "a run overflows the scanline",
                    });
                }
                for pixel in x..x + run {
                    out[pixel * 4 + channel] = value;
                }
                x += run;
            } else {
                let count = usize::from(count);
                if count == 0 || x + count > width {
                    return Err(HdrError::Scanline {
                        row,
                        reason: "a literal span is empty or overflows the scanline",
                    });
                }
                let span = bytes
                    .get(offset..offset + count)
                    .ok_or(HdrError::Truncated { row })?;
                for (index, value) in span.iter().enumerate() {
                    out[(x + index) * 4 + channel] = *value;
                }
                offset += count;
                x += count;
            }
        }
    }
    Ok(offset)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HdrImage {
    pub width: u32,
    pub height: u32,
    pub rgbe: Vec<u8>,
}

pub fn rgbe_to_linear(rgbe: [u8; 4]) -> [f32; 3] {
    if rgbe[3] == 0 {
        return [0.0; 3];
    }
    let scale = (f32::from(rgbe[3]) - 136.0).exp2();
    [
        f32::from(rgbe[0]) * scale,
        f32::from(rgbe[1]) * scale,
        f32::from(rgbe[2]) * scale,
    ]
}

pub fn linear_to_rgbe(color: [f32; 3]) -> [u8; 4] {
    let brightest = color[0].max(color[1]).max(color[2]);
    if brightest < 1.0e-32 {
        return [0; 4];
    }
    let exponent = brightest.log2().floor() + 1.0;
    let scale = (8.0 - exponent).exp2();
    let [r, g, b] = color.map(|channel| (channel.max(0.0) * scale).min(255.0) as u8);
    [r, g, b, (exponent + 128.0) as u8]
}

impl HdrImage {
    pub fn paint(width: u32, height: u32, radiance: impl Fn(Vec3) -> Vec3) -> Self {
        let mut rgbe = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            let (sin_theta, cos_theta) = ((y as f32 + 0.5) / height as f32 * PI).sin_cos();
            for x in 0..width {
                let (sin_phi, cos_phi) = ((x as f32 + 0.5) / width as f32 * TAU - PI).sin_cos();
                let direction = Vec3::new(sin_theta * sin_phi, cos_theta, -sin_theta * cos_phi);
                rgbe.extend(linear_to_rgbe(radiance(direction).to_array()));
            }
        }
        Self {
            width,
            height,
            rgbe,
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, HdrError> {
        let mut decoder = HdrDecoder::new(bytes)?;
        decoder.decode_rows(bytes, decoder.height)?;
        Ok(decoder.into_image())
    }

    pub fn pixel(&self, x: u32, y: u32) -> [f32; 3] {
        let index = (y as usize * self.width as usize + x as usize) * 4;
        rgbe_to_linear([
            self.rgbe[index],
            self.rgbe[index + 1],
            self.rgbe[index + 2],
            self.rgbe[index + 3],
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(width: u32, height: u32) -> Vec<u8> {
        format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\nEXPOSURE=1.0\n\n-Y {height} +X {width}\n")
            .into_bytes()
    }

    fn encode_run_length(pixels: &[[u8; 4]]) -> Vec<u8> {
        let width = pixels.len();
        let mut out = vec![2, 2, (width >> 8) as u8, (width & 0xff) as u8];
        let planes: [Vec<u8>; 4] =
            std::array::from_fn(|channel| pixels.iter().map(|pixel| pixel[channel]).collect());
        for plane in &planes {
            let mut x = 0;
            while x < width {
                let value = plane[x];
                let mut run = 1;
                while x + run < width && run < 127 && plane[x + run] == value {
                    run += 1;
                }
                if run >= 3 {
                    out.extend([128 + run as u8, value]);
                    x += run;
                } else {
                    let count = (width - x).min(2);
                    out.push(count as u8);
                    out.extend_from_slice(&plane[x..x + count]);
                    x += count;
                }
            }
        }
        out
    }

    fn sample_row(width: usize, row: usize) -> Vec<[u8; 4]> {
        (0..width)
            .map(|x| {
                let ramp = if x < width / 2 {
                    40
                } else {
                    (x * 7 + row) as u8
                };
                [ramp, 90, (row * 3) as u8, 128 + (x % 3) as u8]
            })
            .collect()
    }

    #[test]
    fn run_length_file_round_trips_across_incremental_budgets() {
        let (width, height) = (37, 5);
        let mut file = header(width, height);
        let rows: Vec<Vec<[u8; 4]>> = (0..height as usize)
            .map(|row| sample_row(width as usize, row))
            .collect();
        for row in &rows {
            file.extend(encode_run_length(row));
        }
        let mut decoder = HdrDecoder::new(&file).unwrap();
        assert_eq!((decoder.width(), decoder.height()), (width, height));
        assert_eq!(decoder.decode_rows(&file, 2).unwrap(), 0..2);
        assert_eq!(decoder.decode_rows(&file, 2).unwrap(), 2..4);
        assert_eq!(decoder.decode_rows(&file, 9).unwrap(), 4..5);
        assert!(decoder.finished());
        let expected: Vec<u8> = rows.iter().flatten().flatten().copied().collect();
        assert_eq!(decoder.rgbe(), expected.as_slice());
    }

    #[test]
    fn flat_scanlines_decode_and_convert_to_linear() {
        let mut file = header(2, 1);
        file.extend([128, 64, 0, 129, 0, 0, 0, 0]);
        let image = HdrImage::decode(&file).unwrap();
        assert_eq!(image.pixel(0, 0), [1.0, 0.5, 0.0]);
        assert_eq!(image.pixel(1, 0), [0.0; 3]);
    }

    #[test]
    fn a_painted_image_keeps_the_radiance_of_each_direction() {
        let sky = |direction: Vec3| {
            if direction.y > 0.0 {
                Vec3::new(6.0, 7.0, 9.0)
            } else {
                Vec3::new(0.02, 0.01, 0.0)
            }
        };
        let image = HdrImage::paint(8, 4, sky);
        for y in 0..4 {
            let expected = if y < 2 {
                [6.0, 7.0, 9.0]
            } else {
                [0.02, 0.01, 0.0]
            };
            for x in 0..8 {
                for (channel, value) in image.pixel(x, y).into_iter().zip(expected) {
                    assert!((channel - value).abs() <= value * 0.02, "{channel} {value}");
                }
            }
        }
    }

    #[test]
    fn errors_name_the_problem() {
        assert_eq!(
            HdrDecoder::new(b"P6\n").unwrap_err(),
            HdrError::Header("the file does not start with #?RADIANCE")
        );
        let flipped = b"#?RADIANCE\n\n+Y 4 +X 4\n".to_vec();
        assert!(matches!(
            HdrDecoder::new(&flipped).unwrap_err(),
            HdrError::Orientation(_)
        ));
        let mut truncated = header(16, 2);
        truncated.extend([2, 2, 0, 16, 130]);
        let mut decoder = HdrDecoder::new(&truncated).unwrap();
        assert_eq!(
            decoder.decode_rows(&truncated, 2).unwrap_err(),
            HdrError::Truncated { row: 0 }
        );
    }
}
