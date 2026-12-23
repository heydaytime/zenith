use std::error::Error;
use std::path::PathBuf;

use zenith_core::scene::Scene;
use zenith_diorama::{Blend, DioramaScene, FIRST_MASK, SHEET_VALUES};
use zenith_headless::{Headless, RgbaImage};

pub const STAGE: [f32; 16] = [
    0.0, 0.0, 1920.0, 1080.0, 0.06, 0.09, 0.13, 0.12, 0.2, 0.28, 0.96, 0.92, 0.84, 1240.0, 380.0,
    1360.0,
];
pub const REST: [f32; 5] = [0.0; 5];
pub const PLATE: [f32; 3] = [0.16, 0.35, 0.42];
pub const DISC: [f32; 3] = [0.93, 0.76, 0.42];

const OPEN: [f32; 4] = [-1.0e6, -1.0e6, 1.0e6, 1.0e6];

#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub slot: u32,
    pub at: [f32; 2],
    pub scale: f32,
    pub depth: f32,
    pub opacity: f32,
    pub picture: [f32; 4],
    pub window: [f32; 4],
    pub mask: [f32; 4],
    pub bleed: [f32; 4],
    pub lifts: [f32; 4],
    pub blend: Blend,
}

impl Default for Sheet {
    fn default() -> Self {
        Self {
            slot: 0,
            at: [0.0; 2],
            scale: 1.0,
            depth: 0.0,
            opacity: 1.0,
            picture: [0.0, 0.0, 1920.0, 1080.0],
            window: OPEN,
            mask: [0.0; 4],
            bleed: [0.0; 4],
            lifts: [12.0, 0.34, 0.32, 0.0],
            blend: Blend::Over,
        }
    }
}

impl Sheet {
    fn values(self) -> impl Iterator<Item = f32> {
        let blend = Blend::ALL
            .iter()
            .position(|&blend| blend == self.blend)
            .unwrap_or_default();
        [self.scale, 0.0, 0.0, self.scale]
            .into_iter()
            .chain([0.0, 0.0, 1.0, 1.0])
            .chain([self.at[0], self.at[1], self.depth, self.opacity])
            .chain(self.picture)
            .chain(self.window)
            .chain(self.mask)
            .chain(self.bleed)
            .chain(self.lifts)
            .chain([self.slot as f32, blend as f32, 0.0, 0.0])
    }
}

pub fn values(sheets: &[Sheet]) -> Vec<f32> {
    let values: Vec<f32> = sheets.iter().flat_map(|sheet| sheet.values()).collect();
    assert_eq!(values.len(), sheets.len() * SHEET_VALUES);
    values
}

pub fn sheets() -> Vec<Sheet> {
    let disc = Sheet {
        slot: 1,
        picture: [-220.0, -220.0, 440.0, 440.0],
        lifts: [18.0, 0.4, 0.32, 0.0],
        ..Sheet::default()
    };
    vec![
        Sheet {
            depth: -0.4,
            bleed: [80.0; 4],
            ..Sheet::default()
        },
        Sheet {
            slot: 4,
            depth: -0.2,
            at: [1240.0, 380.0],
            picture: [-520.0, -520.0, 1040.0, 1040.0],
            lifts: [0.0; 4],
            blend: Blend::Screen,
            ..Sheet::default()
        },
        Sheet {
            at: [560.0, 600.0],
            ..disc
        },
        Sheet {
            at: [980.0, 470.0],
            scale: 0.7,
            depth: 0.3,
            ..disc
        },
        Sheet {
            at: [1420.0, 640.0],
            scale: 1.2,
            depth: 0.7,
            opacity: 0.8,
            ..disc
        },
        Sheet {
            slot: 2,
            depth: 0.4,
            picture: [200.0, 760.0, 1500.0, 180.0],
            mask: [300.0, 700.0, 1300.0, 300.0],
            ..Sheet::default()
        },
        Sheet {
            slot: 3,
            depth: 0.6,
            picture: [1100.0, 120.0, 560.0, 420.0],
            lifts: [0.0; 4],
            blend: Blend::Multiply,
            ..Sheet::default()
        },
    ]
}

fn print(
    name: &str,
    [width, height]: [u32; 2],
    color: impl Fn(f32, f32) -> [f32; 4],
) -> Result<String, Box<dyn Error>> {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let [red, green, blue, alpha] = color(
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            );
            pixels.extend(
                [red * alpha, green * alpha, blue * alpha, alpha]
                    .map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8),
            );
        }
    }
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "{}-{name}-{}.png",
        env!("CARGO_CRATE_NAME"),
        std::thread::current()
            .name()
            .unwrap_or("main")
            .replace(':', "-")
    ));
    RgbaImage {
        width,
        height,
        pixels,
    }
    .save_png(&path)?;
    Ok(path.to_string_lossy().into_owned())
}

fn from_middle(x: f32, y: f32) -> f32 {
    (x - 0.5).hypot(y - 0.5)
}

fn with_alpha([red, green, blue]: [f32; 3], alpha: f32) -> [f32; 4] {
    [red, green, blue, alpha]
}

pub fn printed(headless: &mut Headless) -> Result<DioramaScene, Box<dyn Error>> {
    let prints = [
        (
            0,
            print("plate", [320, 180], |_, _| with_alpha(PLATE, 1.0))?,
        ),
        (
            1,
            print("disc", [256, 256], |x, y| {
                let ring = f32::from(u8::from((from_middle(x, y) - 0.33).abs() < 0.03));
                let edge = (0.47 - from_middle(x, y)) * 128.0;
                with_alpha(
                    DISC.map(|value| value * (1.0 - 0.6 * ring)),
                    edge.clamp(0.0, 1.0),
                )
            })?,
        ),
        (
            2,
            print("strip", [750, 90], |x, _| {
                let stripe = f32::from((x * 25.0) as u8 % 2);
                with_alpha([0.9 - 0.3 * stripe, 0.88, 0.82], 1.0)
            })?,
        ),
        (3, print("tint", [28, 21], |_, _| [0.95, 0.4, 0.35, 0.7])?),
        (
            4,
            print("glow", [128, 128], |x, y| {
                let glow = (1.0 - 2.0 * from_middle(x, y)).max(0.0);
                with_alpha([1.0, 0.8, 0.5], 0.6 * glow * glow)
            })?,
        ),
        (
            FIRST_MASK + 2,
            print("mask", [325, 75], |x, _| {
                with_alpha([1.0; 3], (4.0 * (0.5 - (x - 0.5).abs())).min(1.0))
            })?,
        ),
    ];
    let mut scene = DioramaScene::new(&mut headless.init())?;
    for (slot, path) in &prints {
        scene.bind_texture(headless.assets(), *slot, path)?;
    }
    scene.command("stage", &STAGE)?;
    scene.command("look", &REST)?;
    scene.command("sheets", &values(&sheets()))?;
    Ok(scene)
}
