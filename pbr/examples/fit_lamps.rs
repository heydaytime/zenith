use std::f64::consts::{PI, TAU};
use std::path::Path;

use zenith_pbr::lamps::FIT_SIZE;
use zenith_pbr::pack::f16_bits;

const SAMPLES: usize = 40;
const STEPS: usize = 200;
const RESTARTS: usize = 3;
const MIN_ALPHA: f64 = 0.0016;

type V3 = [f64; 3];
type M3 = [V3; 3];
type Shape = [f64; 4];

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn scaled(a: V3, by: f64) -> V3 {
    a.map(|value| value * by)
}

fn unit(a: V3) -> V3 {
    scaled(a, dot(a, a).sqrt().recip())
}

fn times(m: &M3, v: V3) -> V3 {
    m.map(|row| dot(row, v))
}

fn product(a: &M3, b: &M3) -> M3 {
    a.map(|row| std::array::from_fn(|column| (0..3).map(|k| row[k] * b[k][column]).sum()))
}

fn determinant(m: &M3) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

fn inverse(m: &M3) -> M3 {
    let scale = determinant(m).recip();
    std::array::from_fn(|row| {
        std::array::from_fn(|column| {
            let [a, b] = [(column + 1) % 3, (column + 2) % 3];
            let [c, d] = [(row + 1) % 3, (row + 2) % 3];
            (m[a][c] * m[b][d] - m[a][d] * m[b][c]) * scale
        })
    })
}

#[derive(Clone, Copy)]
struct Lobe {
    view: V3,
    alpha: f64,
}

impl Lobe {
    fn eval(&self, light: V3) -> (f64, f64) {
        if light[2] <= 0.0 {
            return (0.0, 0.0);
        }
        let half = unit(std::array::from_fn(|axis| self.view[axis] + light[axis]));
        let a2 = self.alpha * self.alpha;
        let below = (half[2] * a2 - half[2]) * half[2] + 1.0;
        let d = a2 / (PI * below * below);
        let (v, l) = (self.view[2], light[2]);
        let smith = |other: f64, own: f64| other * ((own - a2 * own) * own + a2).sqrt();
        let vis = 0.5 / (smith(l, v) + smith(v, l));
        (
            d * vis * l,
            d * half[2] / (4.0 * dot(self.view, half)).max(1e-12),
        )
    }

    fn sample(&self, u: [f64; 2]) -> V3 {
        let a2 = self.alpha * self.alpha;
        let cos = ((1.0 - u[0]) / (1.0 + (a2 - 1.0) * u[0])).sqrt();
        let sin = (1.0 - cos * cos).max(0.0).sqrt();
        let (y, x) = (u[1] * TAU).sin_cos();
        let half = [sin * x, sin * y, cos];
        let along = 2.0 * dot(self.view, half);
        std::array::from_fn(|axis| along * half[axis] - self.view[axis])
    }
}

struct Fitted {
    m: M3,
    inverse: M3,
    determinant: f64,
    amplitude: f64,
}

impl Fitted {
    fn new(frame: &M3, shape: V3, amplitude: f64) -> Self {
        let m = product(
            frame,
            &[
                [shape[0], 0.0, shape[2]],
                [0.0, shape[1], 0.0],
                [0.0, 0.0, 1.0],
            ],
        );
        Self {
            inverse: inverse(&m),
            determinant: determinant(&m).abs(),
            m,
            amplitude,
        }
    }

    fn pdf(&self, light: V3) -> f64 {
        let original = unit(times(&self.inverse, light));
        let stretched = times(&self.m, original);
        let length = dot(stretched, stretched).sqrt();
        original[2].max(0.0) / PI * length.powi(3) / self.determinant
    }

    fn sample(&self, u: [f64; 2]) -> V3 {
        let (radius, cos) = (u[0].sqrt(), (1.0 - u[0]).sqrt());
        let (y, x) = (u[1] * TAU).sin_cos();
        unit(times(&self.m, [radius * x, radius * y, cos]))
    }
}

fn grid() -> impl Iterator<Item = [f64; 2]> {
    let at = |index: usize| (index as f64 + 0.5) / SAMPLES as f64;
    (0..SAMPLES * SAMPLES).map(move |index| [at(index % SAMPLES), at(index / SAMPLES)])
}

fn error(lobe: &Lobe, fit: &Fitted) -> f64 {
    let mut total = 0.0;
    for u in grid() {
        for light in [fit.sample(u), lobe.sample(u)] {
            let (wanted, lobe_pdf) = lobe.eval(light);
            let pdf = fit.pdf(light);
            let difference = (wanted - fit.amplitude * pdf).abs();
            if pdf + lobe_pdf > 0.0 {
                total += difference.powi(2) / (pdf + lobe_pdf);
            }
        }
    }
    total / (SAMPLES * SAMPLES) as f64
}

fn minimize(start: Shape, free: usize, cost: &impl Fn(Shape) -> f64) -> (f64, Shape) {
    let mut simplex: Vec<(f64, Shape)> = (0..=free)
        .map(|corner| {
            let mut point = start;
            if corner > 0 {
                point[corner - 1] += 0.05;
            }
            (cost(point), point)
        })
        .collect();
    for _ in 0..STEPS {
        simplex.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (best, worst) = (simplex[0].0, simplex[free]);
        if 2.0 * (worst.0 - best).abs() < 1e-5 * (worst.0.abs() + best.abs()) {
            break;
        }
        let center: Shape = std::array::from_fn(|axis| {
            simplex[..free].iter().map(|(_, p)| p[axis]).sum::<f64>() / free as f64
        });
        let toward = |by: f64| {
            let point =
                std::array::from_fn(|axis| center[axis] + by * (worst.1[axis] - center[axis]));
            (cost(point), point)
        };
        let reflected = toward(-1.0);
        if reflected.0 < best {
            let further = toward(-2.0);
            simplex[free] = if further.0 < reflected.0 {
                further
            } else {
                reflected
            };
        } else if reflected.0 < simplex[free - 1].0 {
            simplex[free] = reflected;
        } else {
            let nearer = toward(0.5);
            if nearer.0 < worst.0 {
                simplex[free] = nearer;
            } else {
                let keep = simplex[0].1;
                for entry in &mut simplex[1..] {
                    let point =
                        std::array::from_fn(|axis| f64::midpoint(keep[axis], entry.1[axis]));
                    *entry = (cost(point), point);
                }
            }
        }
    }
    simplex.sort_by(|a, b| a.0.total_cmp(&b.0));
    simplex[0]
}

fn average(lobe: &Lobe) -> (f64, V3) {
    let (mut amplitude, mut mean) = (0.0, [0.0; 3]);
    for u in grid() {
        let light = lobe.sample(u);
        let (value, pdf) = lobe.eval(light);
        if pdf > 0.0 {
            let weight = value / pdf;
            amplitude += weight;
            for axis in 0..3 {
                mean[axis] += weight * light[axis];
            }
        }
    }
    mean[1] = 0.0;
    (amplitude / (SAMPLES * SAMPLES) as f64, unit(mean))
}

fn row(roughness: usize) -> Vec<[u16; 4]> {
    let perceptual = roughness as f64 / (FIT_SIZE - 1) as f64;
    let alpha = (perceptual * perceptual).max(MIN_ALPHA);
    let mut shape = [alpha, alpha, 0.0, 0.0];
    (0..FIT_SIZE)
        .map(|step| {
            let x = step as f64 / (FIT_SIZE - 1) as f64;
            let cos = (1.0 - x * x).max(1e-3);
            let lobe = Lobe {
                view: [(1.0 - cos * cos).sqrt(), 0.0, cos],
                alpha,
            };
            let (amplitude, mean) = average(&lobe);
            let straight = step == 0;
            let lean = if straight {
                0.0
            } else {
                mean[0].atan2(mean[2])
            };
            let fitted = |[x, y, skew, tilt]: Shape| {
                let (sin, cos) = (lean + tilt).sin_cos();
                let frame = [[cos, 0.0, sin], [0.0, 1.0, 0.0], [-sin, 0.0, cos]];
                let y = if straight { x } else { y };
                Fitted::new(&frame, [x, y, skew], amplitude)
            };
            let cost = |point: Shape| {
                if point[0] < 1e-5 || point[1] < 1e-5 {
                    return 1e30;
                }
                error(&lobe, &fitted(point))
            };
            let free = if straight { 1 } else { 4 };
            let mut best = (f64::INFINITY, shape);
            for start in [
                shape,
                [alpha, alpha, 0.0, 0.0],
                [alpha * cos, alpha, 0.0, 0.0],
            ] {
                let mut found = (f64::INFINITY, start);
                for _ in 0..RESTARTS {
                    found = minimize(found.1, free, &cost);
                }
                if found.0 < best.0 {
                    best = found;
                }
            }
            shape = best.1;
            let inverse = fitted(shape).inverse;
            let middle = inverse[1][1];
            [inverse[0][0], inverse[0][2], inverse[2][0], inverse[2][2]]
                .map(|value| f16_bits((value / middle) as f32))
        })
        .collect()
}

fn main() -> std::io::Result<()> {
    let rows: Vec<Vec<[u16; 4]>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..FIT_SIZE)
            .map(|roughness| scope.spawn(move || row(roughness)))
            .collect();
        workers
            .into_iter()
            .filter_map(|worker| worker.join().ok())
            .collect()
    });
    let table: Vec<[u16; 4]> = rows.into_iter().flatten().collect();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lamps.bin");
    std::fs::write(path, bytemuck::cast_slice::<[u16; 4], u8>(&table))
}
