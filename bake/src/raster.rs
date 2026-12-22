use rayon::prelude::*;
use std::f64::consts::PI;

#[derive(Clone)]
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub data: Vec<f32>,
}

impl Raster {
    pub fn new(width: usize, height: usize, channels: usize) -> Self {
        Self {
            width,
            height,
            channels,
            data: vec![0.0; width * height * channels],
        }
    }

    pub fn row_len(&self) -> usize {
        self.width * self.channels
    }

    pub fn from_bytes(
        width: usize,
        height: usize,
        channels: usize,
        bytes: &[u8],
        lut: &[f32; 256],
    ) -> Self {
        let data = bytes
            .par_iter()
            .map(|&byte| lut[usize::from(byte)])
            .collect();
        Self {
            width,
            height,
            channels,
            data,
        }
    }

    pub fn to_bytes(&self, encode: fn(f32) -> u8) -> Vec<u8> {
        self.data.par_iter().map(|&value| encode(value)).collect()
    }

    pub fn resized(&self, width: usize, height: usize) -> Self {
        let wide = self.resize_columns(width);
        wide.resize_rows(height)
    }

    fn resize_columns(&self, width: usize) -> Self {
        let taps = lanczos_taps(self.width, width);
        let channels = self.channels;
        let source_width = self.width as isize;
        let mut out = Self::new(width, self.height, channels);
        let out_row = out.row_len();
        out.data
            .par_chunks_mut(out_row)
            .zip(self.data.par_chunks(self.row_len()))
            .for_each(|(target, source)| {
                for (x, (start, weights)) in taps.iter().enumerate() {
                    for channel in 0..channels {
                        let mut sum = 0.0f32;
                        for (offset, weight) in weights.iter().enumerate() {
                            let column =
                                (start + offset as isize).rem_euclid(source_width) as usize;
                            sum += weight * source[column * channels + channel];
                        }
                        target[x * channels + channel] = sum;
                    }
                }
            });
        out
    }

    fn resize_rows(&self, height: usize) -> Self {
        let taps = lanczos_taps(self.height, height);
        let row = self.row_len();
        let last = self.height as isize - 1;
        let mut out = Self::new(self.width, height, self.channels);
        out.data
            .par_chunks_mut(row)
            .zip(taps.par_iter())
            .for_each(|(target, (start, weights))| {
                for (offset, &weight) in weights.iter().enumerate() {
                    let source_row = (start + offset as isize).clamp(0, last) as usize;
                    let source = &self.data[source_row * row..(source_row + 1) * row];
                    for (value, &sample) in target.iter_mut().zip(source) {
                        *value += weight * sample;
                    }
                }
            });
        out
    }

    pub fn blurred(&self, sigma: f64) -> Self {
        let radius = (sigma * 3.0).ceil() as isize;
        let mut kernel: Vec<f32> = (-radius..=radius)
            .map(|offset| (-(offset * offset) as f64 / (2.0 * sigma * sigma)).exp() as f32)
            .collect();
        let total: f32 = kernel.iter().sum();
        for weight in &mut kernel {
            *weight /= total;
        }
        let channels = self.channels;
        let width = self.width as isize;
        let mut across = Self::new(self.width, self.height, channels);
        across
            .data
            .par_chunks_mut(self.row_len())
            .zip(self.data.par_chunks(self.row_len()))
            .for_each(|(target, source)| {
                for x in 0..self.width {
                    for channel in 0..channels {
                        let mut sum = 0.0f32;
                        for (index, weight) in kernel.iter().enumerate() {
                            let column =
                                (x as isize + index as isize - radius).rem_euclid(width) as usize;
                            sum += weight * source[column * channels + channel];
                        }
                        target[x * channels + channel] = sum;
                    }
                }
            });
        let row = self.row_len();
        let last = self.height as isize - 1;
        let mut out = Self::new(self.width, self.height, channels);
        out.data
            .par_chunks_mut(row)
            .enumerate()
            .for_each(|(y, target)| {
                for (index, &weight) in kernel.iter().enumerate() {
                    let source_row = (y as isize + index as isize - radius).clamp(0, last) as usize;
                    let source = &across.data[source_row * row..(source_row + 1) * row];
                    for (value, &sample) in target.iter_mut().zip(source) {
                        *value += weight * sample;
                    }
                }
            });
        out
    }
}

fn lanczos(x: f64) -> f64 {
    const LOBES: f64 = 3.0;
    if x == 0.0 {
        return 1.0;
    }
    if x.abs() >= LOBES {
        return 0.0;
    }
    let px = PI * x;
    LOBES * px.sin() * (px / LOBES).sin() / (px * px)
}

fn lanczos_taps(source: usize, target: usize) -> Vec<(isize, Vec<f32>)> {
    let scale = source as f64 / target as f64;
    let stretch = scale.max(1.0);
    let support = 3.0 * stretch;
    (0..target)
        .map(|index| {
            let center = (index as f64 + 0.5) * scale;
            let start = (center - support).floor() as isize;
            let end = (center + support).ceil() as isize;
            let raw: Vec<f64> = (start..end)
                .map(|tap| lanczos((tap as f64 + 0.5 - center) / stretch))
                .collect();
            let total: f64 = raw.iter().sum();
            (
                start,
                raw.iter().map(|weight| (weight / total) as f32).collect(),
            )
        })
        .collect()
}

pub fn srgb_to_linear_lut() -> [f32; 256] {
    let mut lut = [0.0f32; 256];
    for (index, value) in lut.iter_mut().enumerate() {
        let encoded = index as f64 / 255.0;
        let linear = if encoded <= 0.04045 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        };
        *value = linear as f32;
    }
    lut
}

pub fn unit_lut() -> [f32; 256] {
    let mut lut = [0.0f32; 256];
    for (index, value) in lut.iter_mut().enumerate() {
        *value = index as f32 / 255.0;
    }
    lut
}

pub fn encode_srgb(linear: f32) -> u8 {
    let clamped = f64::from(linear.clamp(0.0, 1.0));
    let encoded = if clamped <= 0.003_130_8 {
        clamped * 12.92
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round() as u8
}

pub fn encode_unit(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}
