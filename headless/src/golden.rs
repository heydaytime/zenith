use std::path::{Path, PathBuf};

use crate::image::RgbaImage;

pub const BLESS_VARIABLE: &str = "ZENITH_BLESS";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    pub max_mean_error: f64,
    pub max_differing_share: f64,
    pub pixel_threshold: u8,
}

impl Default for Tolerance {
    fn default() -> Self {
        Self {
            max_mean_error: 1.5,
            max_differing_share: 0.01,
            pixel_threshold: 16,
        }
    }
}

impl Tolerance {
    pub const REPEAT: Self = Self {
        max_mean_error: 0.05,
        max_differing_share: 1.0e-3,
        pixel_threshold: 2,
    };

    pub fn accepts(&self, comparison: &Comparison) -> bool {
        comparison.mean_error <= self.max_mean_error
            && comparison.differing_share <= self.max_differing_share
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comparison {
    pub mean_error: f64,
    pub differing_share: f64,
}

#[derive(Debug, thiserror::Error)]
pub enum GoldenError {
    #[error("golden image {path} is missing; run with {BLESS_VARIABLE}=1 to create it")]
    Missing { path: String },
    #[error("image is {actual_width}x{actual_height} but golden {path} is {width}x{height}")]
    SizeMismatch {
        path: String,
        width: u32,
        height: u32,
        actual_width: u32,
        actual_height: u32,
    },
    #[error(
        "image differs from golden {path}: mean error {mean_error:.3} (max {max_mean_error}), {differing_percent:.3}% of pixels differ (max {max_percent}%); actual and diff written to {failures}"
    )]
    Mismatch {
        path: String,
        mean_error: f64,
        max_mean_error: f64,
        differing_percent: f64,
        max_percent: f64,
        failures: String,
    },
    #[error(transparent)]
    Io(#[from] crate::HeadlessError),
}

pub fn compare(
    actual: &RgbaImage,
    expected: &RgbaImage,
    pixel_threshold: u8,
) -> (Comparison, RgbaImage) {
    let mut total_error = 0_u64;
    let mut differing = 0_u64;
    let mut diff = Vec::with_capacity(actual.pixels.len());
    for (a, e) in actual
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(expected.pixels.as_chunks::<4>().0)
    {
        let errors = [0, 1, 2].map(|channel| a[channel].abs_diff(e[channel]));
        total_error += errors.iter().map(|error| u64::from(*error)).sum::<u64>();
        let worst = errors.into_iter().max().unwrap_or(0);
        if worst > pixel_threshold {
            differing += 1;
        }
        let shown = worst.saturating_mul(4);
        diff.extend_from_slice(&[shown, shown, shown, 255]);
    }
    let pixels = (actual.pixels.len() / 4).max(1) as f64;
    (
        Comparison {
            mean_error: total_error as f64 / (pixels * 3.0),
            differing_share: differing as f64 / pixels,
        },
        RgbaImage {
            width: actual.width,
            height: actual.height,
            pixels: diff,
        },
    )
}

fn blessing() -> bool {
    std::env::var(BLESS_VARIABLE).is_ok_and(|value| value == "1")
}

pub fn assert_golden(
    dir: &Path,
    name: &str,
    image: &RgbaImage,
    tolerance: Tolerance,
) -> Result<Comparison, GoldenError> {
    let path = dir.join(format!("{name}.png"));
    if blessing() {
        image.save_png(&path)?;
        return Ok(Comparison {
            mean_error: 0.0,
            differing_share: 0.0,
        });
    }
    if !path.exists() {
        return Err(GoldenError::Missing {
            path: path.display().to_string(),
        });
    }
    let expected = RgbaImage::load_png(&path)?;
    if (expected.width, expected.height) != (image.width, image.height) {
        return Err(GoldenError::SizeMismatch {
            path: path.display().to_string(),
            width: expected.width,
            height: expected.height,
            actual_width: image.width,
            actual_height: image.height,
        });
    }
    let (comparison, diff) = compare(image, &expected, tolerance.pixel_threshold);
    if tolerance.accepts(&comparison) {
        return Ok(comparison);
    }
    let failures: PathBuf = dir.join("failures");
    image.save_png(&failures.join(format!("{name}.actual.png")))?;
    diff.save_png(&failures.join(format!("{name}.diff.png")))?;
    Err(GoldenError::Mismatch {
        path: path.display().to_string(),
        mean_error: comparison.mean_error,
        max_mean_error: tolerance.max_mean_error,
        differing_percent: comparison.differing_share * 100.0,
        max_percent: tolerance.max_differing_share * 100.0,
        failures: failures.display().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, value: u8) -> RgbaImage {
        RgbaImage {
            width,
            height,
            pixels: [value, value, value, 255].repeat((width * height) as usize),
        }
    }

    #[test]
    fn identical_images_have_no_error() {
        let image = solid(4, 4, 90);
        let (comparison, _) = compare(&image, &image, 2);
        assert!(comparison.mean_error.abs() < f64::EPSILON);
        assert!(comparison.differing_share.abs() < f64::EPSILON);
    }

    #[test]
    fn one_changed_pixel_is_counted() {
        let base = solid(10, 10, 100);
        let mut changed = base.clone();
        changed.pixels[0] = 200;
        let (comparison, diff) = compare(&changed, &base, 8);
        assert!((comparison.differing_share - 0.01).abs() < 1e-12);
        assert!((comparison.mean_error - 100.0 / 300.0).abs() < 1e-12);
        assert_eq!(diff.pixel(0, 0), [255, 255, 255, 255]);
        assert_eq!(diff.pixel(1, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn a_repeat_render_may_differ_in_stray_pixels_but_not_in_a_region() {
        let base = solid(100, 100, 100);
        let mut stray = base.clone();
        for pixel in 0..5 {
            stray.pixels[pixel * 4] = 140;
        }
        let (comparison, _) = compare(&stray, &base, Tolerance::REPEAT.pixel_threshold);
        assert!(Tolerance::REPEAT.accepts(&comparison), "{comparison:?}");
        let mut region = base.clone();
        for pixel in 0..40 {
            region.pixels[pixel * 4] = 104;
        }
        let (comparison, _) = compare(&region, &base, Tolerance::REPEAT.pixel_threshold);
        assert!(!Tolerance::REPEAT.accepts(&comparison), "{comparison:?}");
        let mut shifted = solid(100, 100, 101);
        shifted.pixels[0] = 100;
        let (comparison, _) = compare(&shifted, &base, Tolerance::REPEAT.pixel_threshold);
        assert!(!Tolerance::REPEAT.accepts(&comparison), "{comparison:?}");
    }

    #[test]
    fn png_round_trip_preserves_pixels() {
        let mut image = solid(3, 2, 10);
        image.pixels[5] = 77;
        let bytes = image.encode_png().unwrap();
        assert_eq!(crate::image::decode_png(&bytes).unwrap(), image);
    }
}
