use crate::raster::Raster;
use rayon::prelude::*;
use std::f64::consts::PI;

pub const METRES_PER_LEVEL: f64 = 6400.0 / 255.0;
pub const EXAGGERATION: f64 = 12.0;
const EARTH_RADIUS: f64 = 6_371_000.0;
const SMOOTHING_SIGMA: f64 = 1.5;

pub fn heights(levels: &[u8], width: usize, height: usize) -> Raster {
    let mut raster = Raster::new(width, height, 1);
    raster
        .data
        .par_iter_mut()
        .zip(levels.par_iter())
        .for_each(|(value, &level)| *value = (f64::from(level) * METRES_PER_LEVEL) as f32);
    replace_dropout_column(&mut raster);
    raster
}

fn replace_dropout_column(raster: &mut Raster) {
    for row in raster.data.chunks_mut(raster.width) {
        if let [first, .., before_last, last] = row {
            *last = (*first + *before_last) / 2.0;
        }
    }
}

pub fn normals(heights: &Raster, water: &[u8]) -> Raster {
    let smooth = heights.blurred(SMOOTHING_SIGMA);
    let width = smooth.width;
    let height = smooth.height;
    let step = PI / height as f64;
    let mut out = Raster::new(width, height, 2);
    out.data
        .par_chunks_mut(width * 2)
        .enumerate()
        .for_each(|(y, target)| {
            let latitude = PI / 2.0 - (y as f64 + 0.5) * step;
            let cosine = latitude.cos();
            let span = ((1.0 / cosine).round() as usize).clamp(1, width / 16);
            let east_metres = 2.0 * span as f64 * step * EARTH_RADIUS * cosine;
            let north_metres = 2.0 * step * EARTH_RADIUS;
            let row = |r: usize| &smooth.data[r * width..(r + 1) * width];
            let here = row(y);
            let north = row(y.saturating_sub(1));
            let south = row((y + 1).min(height - 1));
            for x in 0..width {
                if water[y * width + x] != 0 {
                    continue;
                }
                let east = here[(x + span) % width];
                let west = here[(x + width - span) % width];
                let slope_east = f64::from(east - west) / east_metres * EXAGGERATION;
                let slope_north = f64::from(north[x] - south[x]) / north_metres * EXAGGERATION;
                let length = (slope_east * slope_east + slope_north * slope_north + 1.0).sqrt();
                target[x * 2] = (-slope_east / length) as f32;
                target[x * 2 + 1] = (-slope_north / length) as f32;
            }
        });
    out
}

pub fn encode_signed(value: f32) -> u8 {
    ((value.clamp(-1.0, 1.0) * 0.5 + 0.5) * 255.0).round() as u8
}
