mod measure;
mod paths;

use std::io::Write;
use std::path::{Path as FilePath, PathBuf};
use std::process::ExitCode;

use zenith_core::glam::UVec2;
use zenith_core::quality::Quality;
use zenith_core::scene::Scene;
use zenith_headless::{Headless, HeadlessError, Offscreen, RgbaImage};
use zenith_scenes::AnyScene;

use measure::{Fidelity, Picture, average, fidelity, flicker, shimmer};
use paths::{PATHS, Path};

const USAGE: &str = "usage: zenith-fidelity [--paths NAME[,NAME...]] [--scales S[,S...]] [--size WxH] [--truth FOLDER] [--save FOLDER]";
const STEP_SECONDS: f32 = 1.0 / 60.0;
const FRAMES: u32 = 72;
const MEASURED: [u32; 6] = [23, 24, 47, 48, 71, 72];
const SUPERSAMPLING: u32 = 4;
const TRUTH_HOLD: u32 = 32;
const REST: u32 = 64;
const REST_WATCHED: u32 = 32;

#[derive(Debug, thiserror::Error)]
enum FidelityError {
    #[error("{0}\n{USAGE}")]
    Usage(String),
    #[error(transparent)]
    Headless(#[from] HeadlessError),
    #[error(transparent)]
    Zenith(#[from] zenith_core::ZenithError),
    #[error("writing to stdout failed: {0}")]
    Stdout(#[from] std::io::Error),
}

#[derive(Debug)]
struct Options {
    paths: Vec<&'static Path>,
    scales: Vec<f32>,
    size: UVec2,
    truth: PathBuf,
    save: Option<PathBuf>,
}

fn parse<T: std::str::FromStr>(flag: &str, value: &str) -> Result<T, FidelityError> {
    value
        .parse()
        .map_err(|_| FidelityError::Usage(format!("{flag}: cannot parse `{value}`")))
}

fn options(mut arguments: impl Iterator<Item = String>) -> Result<Options, FidelityError> {
    let mut options = Options {
        paths: PATHS.iter().collect(),
        scales: vec![0.5, 0.67, 1.0],
        size: UVec2::new(960, 540),
        truth: PathBuf::from("target/fidelity"),
        save: None,
    };
    while let Some(flag) = arguments.next() {
        let value = arguments
            .next()
            .ok_or_else(|| FidelityError::Usage(format!("{flag} needs a value")))?;
        match flag.as_str() {
            "--paths" => {
                options.paths = value
                    .split(',')
                    .map(|name| {
                        PATHS.iter().find(|path| path.name == name).ok_or_else(|| {
                            let known: Vec<&str> = PATHS.iter().map(|path| path.name).collect();
                            FidelityError::Usage(format!(
                                "no path `{name}`; the paths are {}",
                                known.join(", ")
                            ))
                        })
                    })
                    .collect::<Result<_, _>>()?;
            }
            "--scales" => {
                options.scales = value
                    .split(',')
                    .map(|scale| parse(&flag, scale))
                    .collect::<Result<_, _>>()?;
            }
            "--size" => {
                let (width, height) = value.split_once('x').ok_or_else(|| {
                    FidelityError::Usage(format!("--size expects WxH, got `{value}`"))
                })?;
                options.size = UVec2::new(parse(&flag, width)?, parse(&flag, height)?);
            }
            "--truth" => options.truth = PathBuf::from(value),
            "--save" => options.save = Some(PathBuf::from(value)),
            _ => return Err(FidelityError::Usage(format!("unknown flag {flag}"))),
        }
    }
    Ok(options)
}

#[derive(Debug)]
struct Run {
    headless: Headless,
    scene: AnyScene,
    target: Offscreen,
    scale: f32,
}

impl Run {
    fn new(path: &Path, size: UVec2, scale: f32) -> Result<Self, FidelityError> {
        let mut headless = Headless::new()?;
        let mut scene = AnyScene::create(path.scene, &mut headless.init())?;
        scene.set_quality(Quality::TOP);
        for (name, arguments) in path.setup {
            scene.command(name, arguments)?;
        }
        for (slot, print) in path.prints {
            let file = FilePath::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../magazine/tests/fixtures")
                .join(format!("{print}.webp"));
            scene.bind_texture(headless.assets(), *slot, &file.to_string_lossy())?;
        }
        let target = headless.offscreen(size);
        let mut run = Self {
            headless,
            scene,
            target,
            scale,
        };
        for _ in 0..path.warmup {
            run.frame(STEP_SECONDS)?;
        }
        path.begin(&mut run.scene)?;
        Ok(run)
    }

    fn frame(&mut self, dt: f32) -> Result<(), FidelityError> {
        self.headless
            .frame(&mut self.scene, &self.target, dt, self.scale)?;
        Ok(())
    }

    fn picture(&self, shrink: u32) -> Result<Picture, FidelityError> {
        let image = self.headless.read(&self.target)?;
        Ok(Picture::shrunk(&image, shrink as usize))
    }
}

fn truth_file(options: &Options, path: &Path, frame: u32) -> PathBuf {
    let UVec2 { x, y } = options.size;
    options
        .truth
        .join(format!("{}-{x}x{y}-{frame}.png", path.name))
}

fn truth(options: &Options, path: &Path) -> Result<Vec<Picture>, FidelityError> {
    let files = MEASURED.map(|frame| truth_file(options, path, frame));
    if !files.iter().all(|file| file.exists()) {
        let mut run = Run::new(path, options.size * SUPERSAMPLING, 1.0)?;
        let mut files = files.iter();
        for frame in 1..=FRAMES {
            path.advance(&mut run.scene, frame, FRAMES)?;
            run.frame(STEP_SECONDS)?;
            if MEASURED.contains(&frame)
                && let Some(file) = files.next()
            {
                for _ in 0..TRUTH_HOLD {
                    run.frame(0.0)?;
                }
                run.picture(SUPERSAMPLING)?.quantized().save_png(file)?;
            }
        }
    }
    files
        .iter()
        .map(|file| Ok(Picture::shrunk(&RgbaImage::load_png(file)?, 1)))
        .collect()
}

#[derive(Debug)]
struct Score {
    moving: Fidelity,
    shimmer: f64,
    stopped: Fidelity,
    rest: Fidelity,
    flicker: f64,
}

fn score(
    options: &Options,
    path: &Path,
    truth: &[Picture],
    scale: f32,
) -> Result<Score, FidelityError> {
    let mut run = Run::new(path, options.size, scale)?;
    let mut moving = Vec::with_capacity(MEASURED.len());
    for frame in 1..=FRAMES {
        path.advance(&mut run.scene, frame, FRAMES)?;
        run.frame(STEP_SECONDS)?;
        if MEASURED.contains(&frame) {
            moving.push(run.picture(1)?);
        }
    }
    let last = &truth[truth.len() - 1];
    for _ in 0..8 {
        run.frame(0.0)?;
    }
    let stopped = fidelity(&run.picture(1)?, last);
    for _ in 8..REST {
        run.frame(0.0)?;
    }
    let rest = run.picture(1)?;
    let mut watched = Vec::with_capacity(REST_WATCHED as usize);
    for _ in 0..REST_WATCHED {
        run.frame(0.0)?;
        watched.push(run.picture(1)?.luma());
    }
    if let Some(folder) = &options.save {
        for (kind, picture) in [("moving", &moving[moving.len() - 1]), ("rest", &rest)] {
            picture
                .quantized()
                .save_png(&folder.join(format!("{}-{scale}-{kind}.png", path.name)))?;
        }
    }
    let each: Vec<Fidelity> = moving
        .iter()
        .zip(truth)
        .map(|(actual, truth)| fidelity(actual, truth))
        .collect();
    let (drawn, _) = moving.as_chunks::<2>();
    let (wanted, _) = truth.as_chunks::<2>();
    let shimmers: Vec<f64> = drawn
        .iter()
        .zip(wanted)
        .map(|(actual, truth)| shimmer(actual, truth))
        .collect();
    Ok(Score {
        moving: average(&each),
        shimmer: shimmers.iter().sum::<f64>() / shimmers.len() as f64,
        stopped,
        rest: fidelity(&rest, last),
        flicker: flicker(&watched),
    })
}

fn cells(fidelity: &Fidelity) -> String {
    format!(
        "{:>5.2} {:>6.2} {:>6.4} {:>6.3} {:>6.3}",
        fidelity.mean_error, fidelity.psnr, fidelity.ssim, fidelity.gradient_error, fidelity.detail
    )
}

fn run() -> Result<(), FidelityError> {
    let options = options(std::env::args().skip(1))?;
    let mut stdout = std::io::stdout().lock();
    let columns = "error   psnr   ssim  edges detail";
    writeln!(
        stdout,
        "{:<14} {:>5} | {columns} shimmer | {columns} | {columns} flicker",
        "path", "scale",
    )?;
    for path in &options.paths {
        let truth = truth(&options, path)?;
        for &scale in &options.scales {
            let score = score(&options, path, &truth, scale)?;
            writeln!(
                stdout,
                "{:<14} {scale:>5.2} | {} {:>7.3} | {} | {} {:>7.3}",
                path.name,
                cells(&score.moving),
                score.shimmer,
                cells(&score.stopped),
                cells(&score.rest),
                score.flicker,
            )?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ignored = writeln!(std::io::stderr(), "zenith-fidelity: {error}");
            ExitCode::FAILURE
        }
    }
}
