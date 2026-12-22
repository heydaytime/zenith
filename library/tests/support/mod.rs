use std::error::Error;
use std::f32::consts::FRAC_PI_2;
use std::path::PathBuf;

use zenith_core::scene::Scene;
use zenith_headless::{Headless, RgbaImage};
use zenith_library::{LibraryScene, PRINTS, VOLUME_VALUES};

pub const NIGHT: [f32; 8] = [1512.0, 860.0, 620.0, 2170.0, 756.0, 430.0, 0.0, 1.0];
pub const COVER: f32 = -FRAC_PI_2;
const PRINTED: u32 = 3;
const FLAT: f32 = 0.5;

const LINEN: f32 = 0.0;
const LEATHER: f32 = 3.0;
const GLOSS: f32 = 6.0;

#[derive(Clone, Copy, Debug)]
pub struct Book {
    pub slot: f32,
    pub at: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub size: f32,
    pub thickness: f32,
    pub round: bool,
    pub material: f32,
    pub gilt: bool,
    pub shown: f32,
    pub cloth: [f32; 3],
}

impl Default for Book {
    fn default() -> Self {
        Self {
            slot: 0.0,
            at: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            size: 1.0,
            thickness: 0.14,
            round: true,
            material: LINEN,
            gilt: false,
            shown: 1.0,
            cloth: [0.03, 0.09, 0.12],
        }
    }
}

impl Book {
    fn values(self) -> impl Iterator<Item = f32> {
        let [x, y, z] = self.at;
        let edges = if self.gilt {
            [0.86, 0.6, 0.24]
        } else {
            [0.78, 0.71, 0.57]
        };
        [self.slot, x, y, z, self.yaw, self.pitch, self.roll]
            .into_iter()
            .chain([self.size, 1.0, self.thickness])
            .chain([f32::from(u8::from(self.round)), self.material])
            .chain([f32::from(u8::from(self.gilt)), self.shown, self.shown, 1.0])
            .chain(self.cloth)
            .chain([0.7, 0.24, 0.05])
            .chain([0.6, 0.08, 0.05])
            .chain([0.8, 0.74, 0.6])
            .chain(edges)
    }
}

pub fn values(books: &[Book]) -> Vec<f32> {
    let values: Vec<f32> = books.iter().flat_map(|book| book.values()).collect();
    assert_eq!(values.len(), books.len() * VOLUME_VALUES);
    values
}

pub fn row(turn: f32) -> Vec<Book> {
    let turned = |amount: f32| (COVER * amount, 0.57 * amount);
    let (yaw, z) = turned(turn);
    let spine = Book::default();
    vec![
        Book {
            slot: 1.0,
            at: [-0.92, 0.0, 0.0],
            thickness: 0.18,
            material: LEATHER,
            gilt: true,
            cloth: [0.16, 0.02, 0.02],
            ..spine
        },
        Book {
            slot: 2.0,
            at: [-0.7, 0.0, 0.0],
            thickness: 0.11,
            round: false,
            material: GLOSS,
            cloth: [0.5, 0.42, 0.3],
            ..spine
        },
        Book {
            at: [0.0, 0.0, z],
            yaw,
            ..spine
        },
        Book {
            slot: 1.0,
            at: [0.7, 0.0, 0.0],
            thickness: 0.18,
            material: LEATHER,
            gilt: true,
            cloth: [0.16, 0.02, 0.02],
            ..spine
        },
        Book {
            slot: 7.0,
            at: [0.93, 0.0, 0.0],
            thickness: 0.13,
            shown: 0.0,
            cloth: [0.6, 0.56, 0.47],
            ..spine
        },
    ]
}

fn print(
    name: &str,
    [width, height]: [u32; 2],
    color: impl Fn(f32, f32) -> [f32; 3],
) -> Result<String, Box<dyn Error>> {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let [red, green, blue] = color(
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            );
            pixels.extend([red, green, blue, 1.0].map(|value| (value * 255.0).round() as u8));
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

fn in_frame(x: f32, y: f32) -> bool {
    let edge = x.min(1.0 - x).min(y.min(1.0 - y));
    (0.1..0.13).contains(&edge)
}

fn in_disc(x: f32, y: f32) -> bool {
    ((x - 0.5) * 0.75).hypot(y - 0.42) < 0.17
}

pub fn printed(headless: &mut Headless) -> Result<LibraryScene, Box<dyn Error>> {
    const CLOTHS: [[f32; 3]; PRINTED as usize] =
        [[0.19, 0.33, 0.38], [0.44, 0.14, 0.13], [0.74, 0.68, 0.58]];
    let mut scene = LibraryScene::new(&mut headless.init())?;
    for (case, cloth) in (0..PRINTED).zip(CLOTHS) {
        let board = print(&format!("board-{case}"), [384, 512], |x, y| {
            if in_disc(x, y) {
                [0.9, 0.62, 0.3]
            } else {
                cloth
            }
        })?;
        let board_relief = print(&format!("board-relief-{case}"), [384, 512], |x, y| {
            if in_frame(x, y) {
                [1.0, 0.3, 1.0]
            } else if in_disc(x, y) {
                [0.0, 0.3, 0.2]
            } else {
                [0.0, FLAT, 0.0]
            }
        })?;
        let bands = |y: f32| (y * 6.0).fract() < 0.12;
        let spine = print(&format!("spine-{case}"), [96, 512], |_, y| {
            if bands(y) { [0.9, 0.62, 0.3] } else { cloth }
        })?;
        let spine_relief = print(&format!("spine-relief-{case}"), [96, 512], |_, y| {
            if bands(y) {
                [1.0, 0.3, 1.0]
            } else {
                [0.0, FLAT, 0.0]
            }
        })?;
        for (print, path) in [
            &board,
            &board_relief,
            &spine,
            &spine_relief,
            &board,
            &board_relief,
        ]
        .into_iter()
        .enumerate()
        {
            scene.bind_texture(headless.assets(), case * PRINTS + print as u32, path)?;
        }
    }
    scene.command("stage", &NIGHT)?;
    scene.command("volumes", &values(&row(1.0)))?;
    Ok(scene)
}
