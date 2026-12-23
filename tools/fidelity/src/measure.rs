use zenith_headless::RgbaImage;

#[derive(Clone, Copy, Debug, Default)]
pub struct Fidelity {
    pub mean_error: f64,
    pub psnr: f64,
    pub ssim: f64,
    pub gradient_error: f64,
    pub detail: f64,
}

#[derive(Clone, Debug)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<[f32; 3]>,
}

const WINDOW: usize = 8;
const STRIDE: usize = 4;
const C1: f64 = 6.5025;
const C2: f64 = 58.5225;

impl Picture {
    pub fn shrunk(image: &RgbaImage, factor: usize) -> Self {
        let source_width = image.width as usize;
        let width = source_width / factor;
        let height = image.height as usize / factor;
        let share = 1.0 / (factor * factor) as f32;
        let mut rgb = vec![[0.0_f32; 3]; width * height];
        for (index, pixel) in image.pixels.as_chunks::<4>().0.iter().enumerate() {
            let slot =
                &mut rgb[index / source_width / factor * width + index % source_width / factor];
            for (sum, value) in slot.iter_mut().zip(pixel) {
                *sum += f32::from(*value) * share;
            }
        }
        Self { width, height, rgb }
    }

    pub fn luma(&self) -> Vec<f32> {
        self.rgb
            .iter()
            .map(|[r, g, b]| 0.2126 * r + 0.7152 * g + 0.0722 * b)
            .collect()
    }

    pub fn quantized(&self) -> RgbaImage {
        let mut pixels = Vec::with_capacity(self.rgb.len() * 4);
        for pixel in &self.rgb {
            pixels.extend(pixel.iter().map(|value| value.round() as u8));
            pixels.push(255);
        }
        RgbaImage {
            width: self.width as u32,
            height: self.height as u32,
            pixels,
        }
    }
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (sum, count) = values.fold((0.0, 0_u64), |(sum, count), value| (sum + value, count + 1));
    sum / count.max(1) as f64
}

fn structural_similarity(width: usize, height: usize, a: &[f32], b: &[f32]) -> f64 {
    let windows = (0..=height - WINDOW)
        .step_by(STRIDE)
        .flat_map(|y| (0..=width - WINDOW).step_by(STRIDE).map(move |x| (x, y)));
    mean(windows.map(|(x, y)| {
        let mut sums = [0.0_f64; 5];
        for row in y..y + WINDOW {
            let span = row * width + x..row * width + x + WINDOW;
            for (p, q) in a[span.clone()].iter().zip(&b[span]) {
                let (p, q) = (f64::from(*p), f64::from(*q));
                sums[0] += p;
                sums[1] += q;
                sums[2] += p * p;
                sums[3] += q * q;
                sums[4] += p * q;
            }
        }
        let [p, q, pp, qq, pq] = sums.map(|sum| sum / (WINDOW * WINDOW) as f64);
        let (var_p, var_q, covariance) = (pp - p * p, qq - q * q, pq - p * q);
        ((2.0 * p * q + C1) * (2.0 * covariance + C2))
            / ((p * p + q * q + C1) * (var_p + var_q + C2))
    }))
}

fn gradients(width: usize, luma: &[f32]) -> impl Iterator<Item = [f32; 2]> {
    luma.windows(width + 1)
        .enumerate()
        .filter(move |(index, _)| index % width + 1 < width)
        .map(move |(_, window)| [window[1] - window[0], window[width] - window[0]])
}

pub fn fidelity(actual: &Picture, truth: &Picture) -> Fidelity {
    let channels = || {
        actual
            .rgb
            .iter()
            .flatten()
            .zip(truth.rgb.iter().flatten())
            .map(|(a, b)| f64::from(a - b))
    };
    let squared = mean(channels().map(|error| error * error));
    let (luma, truth_luma) = (actual.luma(), truth.luma());
    let width = actual.width;
    let energy =
        |luma: &[f32]| mean(gradients(width, luma).map(|[x, y]| f64::from(x * x + y * y))).sqrt();
    Fidelity {
        mean_error: mean(channels().map(f64::abs)),
        psnr: 10.0 * (255.0 * 255.0 / squared.max(1e-9)).log10(),
        ssim: structural_similarity(width, actual.height, &luma, &truth_luma),
        gradient_error: mean(
            gradients(width, &luma)
                .zip(gradients(width, &truth_luma))
                .map(|(a, b)| f64::from((a[0] - b[0]).hypot(a[1] - b[1]))),
        ),
        detail: energy(&luma) / energy(&truth_luma),
    }
}

pub fn average(all: &[Fidelity]) -> Fidelity {
    let of = |read: fn(&Fidelity) -> f64| mean(all.iter().map(read));
    Fidelity {
        mean_error: of(|one| one.mean_error),
        psnr: of(|one| one.psnr),
        ssim: of(|one| one.ssim),
        gradient_error: of(|one| one.gradient_error),
        detail: of(|one| one.detail),
    }
}

pub fn flicker(frames: &[Vec<f32>]) -> f64 {
    let Some(first) = frames.first() else {
        return 0.0;
    };
    let count = frames.len() as f64;
    mean((0..first.len()).map(|pixel| {
        let (sum, squares) = frames.iter().fold((0.0, 0.0), |(sum, squares), frame| {
            let value = f64::from(frame[pixel]);
            (sum + value, squares + value * value)
        });
        (squares / count - (sum / count).powi(2)).max(0.0).sqrt()
    }))
}

pub fn shimmer(actual: &[Picture; 2], truth: &[Picture; 2]) -> f64 {
    let [a, b] = actual.each_ref().map(Picture::luma);
    let [c, d] = truth.each_ref().map(Picture::luma);
    mean((0..a.len()).map(|pixel| f64::from((b[pixel] - a[pixel]) - (d[pixel] - c[pixel])).abs()))
}
