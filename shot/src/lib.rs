use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use zenith_core::quality::Quality;
use zenith_core::scene::Scene;
use zenith_core::texture::memory::MemoryCategory;
use zenith_headless::{Headless, RenderSpec, RgbaImage, Tolerance, compare};
use zenith_scenes::{AnyScene, names};

#[derive(Debug)]
struct Options {
    scene: String,
    width: u32,
    height: u32,
    frames: u32,
    dt: f32,
    quality: Quality,
    pixel_ratio: f32,
    out: PathBuf,
    commands: Vec<(String, Vec<f32>)>,
    textures: Vec<(u32, String)>,
}

#[derive(Debug, thiserror::Error)]
enum ShotError {
    #[error("{0}")]
    Usage(String),
    #[error(transparent)]
    Headless(#[from] zenith_headless::HeadlessError),
    #[error(transparent)]
    Zenith(#[from] zenith_core::ZenithError),
    #[error("writing to stdout failed: {0}")]
    Stdout(#[from] std::io::Error),
}

const USAGE: &str = "usage: zenith-shot --scene <name> [--size WxH] [--frames N] [--dt SECONDS] [--quality LEVEL] [--pixel-ratio R] [--cmd NAME[=A,B,...]]... [--texture SLOT=PATH]... [--out FILE.png]\n       zenith-shot compare <actual.png> <expected.png> [--diff FILE.png]";

fn parse<T: std::str::FromStr>(flag: &str, value: &str) -> Result<T, ShotError> {
    value
        .parse()
        .map_err(|_| ShotError::Usage(format!("{flag}: cannot parse `{value}`\n{USAGE}")))
}

fn command(value: &str) -> Result<(String, Vec<f32>), ShotError> {
    let (name, list) = value.split_once('=').unwrap_or((value, ""));
    let arguments = list
        .split(',')
        .filter(|item| !item.is_empty())
        .map(|item| parse("--cmd", item))
        .collect::<Result<Vec<f32>, ShotError>>()?;
    Ok((name.to_owned(), arguments))
}

fn quality(value: &str) -> Result<Quality, ShotError> {
    Quality::parse(value).ok_or_else(|| {
        ShotError::Usage(format!(
            "--quality expects {}, got `{value}`\n{USAGE}",
            Quality::NAMES
        ))
    })
}

fn texture(value: &str) -> Result<(u32, String), ShotError> {
    let (slot, path) = value
        .split_once('=')
        .ok_or_else(|| ShotError::Usage(format!("--texture expects SLOT=PATH\n{USAGE}")))?;
    Ok((parse("--texture", slot)?, path.to_owned()))
}

fn options(arguments: impl Iterator<Item = String>) -> Result<Options, ShotError> {
    let mut options = Options {
        scene: "lab".to_owned(),
        width: 1280,
        height: 720,
        frames: 60,
        dt: 1.0 / 60.0,
        quality: Quality::TOP,
        pixel_ratio: 1.0,
        out: PathBuf::from("shot.png"),
        commands: Vec::new(),
        textures: Vec::new(),
    };
    let mut arguments = arguments;
    while let Some(flag) = arguments.next() {
        let value = arguments
            .next()
            .ok_or_else(|| ShotError::Usage(format!("{flag} needs a value\n{USAGE}")))?;
        match flag.as_str() {
            "--scene" => options.scene = value,
            "--size" => {
                let (width, height) = value
                    .split_once('x')
                    .ok_or_else(|| ShotError::Usage(format!("--size expects WxH\n{USAGE}")))?;
                options.width = parse("--size", width)?;
                options.height = parse("--size", height)?;
            }
            "--frames" => options.frames = parse("--frames", &value)?,
            "--dt" => options.dt = parse("--dt", &value)?,
            "--quality" => options.quality = quality(&value)?,
            "--pixel-ratio" => options.pixel_ratio = parse("--pixel-ratio", &value)?,
            "--out" => options.out = PathBuf::from(value),
            "--cmd" => options.commands.push(command(&value)?),
            "--texture" => options.textures.push(texture(&value)?),
            _ => return Err(ShotError::Usage(format!("unknown flag {flag}\n{USAGE}"))),
        }
    }
    Ok(options)
}

fn compare_images(arguments: &[String]) -> Result<(), ShotError> {
    let (actual_path, expected_path, diff_path) = match arguments {
        [actual, expected] => (actual, expected, None),
        [actual, expected, flag, diff] if flag == "--diff" => (actual, expected, Some(diff)),
        _ => return Err(ShotError::Usage(USAGE.to_owned())),
    };
    let actual = RgbaImage::load_png(std::path::Path::new(actual_path))?;
    let expected = RgbaImage::load_png(std::path::Path::new(expected_path))?;
    if (actual.width, actual.height) != (expected.width, expected.height) {
        return Err(ShotError::Usage(format!(
            "{actual_path} is {}x{} but {expected_path} is {}x{}",
            actual.width, actual.height, expected.width, expected.height
        )));
    }
    let tolerance = Tolerance::default();
    let (comparison, diff) = compare(&actual, &expected, tolerance.pixel_threshold);
    if let Some(path) = diff_path {
        diff.save_png(std::path::Path::new(path))?;
    }
    writeln!(
        std::io::stdout().lock(),
        "mean_error={:.4} differing_share={:.6} pixel_threshold={} within_golden_tolerance={}",
        comparison.mean_error,
        comparison.differing_share,
        tolerance.pixel_threshold,
        tolerance.accepts(&comparison)
    )?;
    Ok(())
}

fn run() -> Result<(), ShotError> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(("compare", rest)) = arguments
        .split_first()
        .map(|(first, rest)| (first.as_str(), rest))
    {
        return compare_images(rest);
    }
    let options = options(arguments.into_iter())?;
    let mut headless = Headless::new()?;
    let mut scene = AnyScene::create(&options.scene, &mut headless.init())?;
    for (name, arguments) in &options.commands {
        scene.command(name, arguments)?;
    }
    for (slot, path) in &options.textures {
        scene.bind_texture(headless.assets(), *slot, path)?;
    }
    let spec = RenderSpec {
        quality: options.quality,
        pixel_ratio: options.pixel_ratio,
        ..RenderSpec::new(options.width, options.height, options.frames, options.dt)
    };
    let rendered = headless.render(&mut scene, &spec)?;
    rendered.image.save_png(&options.out)?;
    let stats = headless.stats();
    let mut stdout = std::io::stdout().lock();
    writeln!(
        stdout,
        "{} {}x{} quality={} frames={} cpu_ms_per_frame={:.3} adapter=\"{}\" scenes=[{}] out={}",
        scene.name(),
        options.width,
        options.height,
        options.quality.name(),
        options.frames,
        rendered.cpu_ms_per_frame,
        headless.gpu().description(),
        names().join(","),
        options.out.display(),
    )?;
    for pass in stats.passes() {
        writeln!(stdout, "gpu {} mean_ms={:.3}", pass.name, pass.ms.mean())?;
    }
    let memory = headless.gpu().memory().report();
    let mib = |bytes: u64| bytes as f64 / f64::from(1 << 20);
    write!(stdout, "memory total_mib={:.2}", mib(memory.total()))?;
    for category in MemoryCategory::ALL {
        write!(
            stdout,
            " {}={:.2}",
            category.name().replace(' ', "_"),
            mib(memory.bytes(category))
        )?;
    }
    writeln!(stdout)?;
    Ok(())
}

#[must_use]
pub fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ignored = writeln!(std::io::stderr(), "zenith-shot: {error}");
            ExitCode::FAILURE
        }
    }
}
