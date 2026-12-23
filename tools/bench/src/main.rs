use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zenith_core::glam::UVec2;
use zenith_core::quality::Quality;
use zenith_core::scene::Scene;
use zenith_headless::Headless;
use zenith_scenes::{AnyScene, names};

const USAGE: &str = "usage: zenith-bench [--scene NAME] [--size WxH[,WxH...]] [--seconds S] [--warmup N] [--quality LEVEL[,LEVEL...]] [--pixel-ratio R] [--pace flat|HZ[,...]] [--cmd NAME[=A,B,...]]... [--texture SLOT=PATH]... [--out FILE.json]";
const STEP_SECONDS: f32 = 1.0 / 60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pace {
    Flat,
    Hz(f64),
}

impl Pace {
    fn label(self) -> String {
        match self {
            Self::Flat => "flat".to_owned(),
            Self::Hz(hz) => format!("{hz}hz"),
        }
    }
}

#[derive(Debug)]
struct Options {
    scene: String,
    sizes: Vec<UVec2>,
    qualities: Vec<Quality>,
    pixel_ratio: f32,
    paces: Vec<Pace>,
    seconds: f64,
    warmup: u32,
    commands: Vec<(String, Vec<f32>)>,
    textures: Vec<(u32, String)>,
    out: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
enum BenchError {
    #[error("{0}\n{USAGE}")]
    Usage(String),
    #[error(transparent)]
    Headless(#[from] zenith_headless::HeadlessError),
    #[error(transparent)]
    Zenith(#[from] zenith_core::ZenithError),
    #[error("{path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
    #[error("writing to stdout failed: {0}")]
    Stdout(#[from] std::io::Error),
}

fn parse<T: std::str::FromStr>(flag: &str, value: &str) -> Result<T, BenchError> {
    value
        .parse()
        .map_err(|_| BenchError::Usage(format!("{flag}: cannot parse `{value}`")))
}

fn list<T>(
    flag: &str,
    value: &str,
    item: impl Fn(&str) -> Result<T, BenchError>,
) -> Result<Vec<T>, BenchError> {
    let items = value
        .split(',')
        .filter(|part| !part.is_empty())
        .map(item)
        .collect::<Result<Vec<T>, BenchError>>()?;
    if items.is_empty() {
        return Err(BenchError::Usage(format!(
            "{flag} needs at least one value"
        )));
    }
    Ok(items)
}

fn size(value: &str) -> Result<UVec2, BenchError> {
    let (width, height) = value
        .split_once('x')
        .ok_or_else(|| BenchError::Usage(format!("--size expects WxH, got `{value}`")))?;
    Ok(UVec2::new(
        parse("--size", width)?,
        parse("--size", height)?,
    ))
}

fn quality(value: &str) -> Result<Quality, BenchError> {
    Quality::parse(value).ok_or_else(|| {
        BenchError::Usage(format!(
            "--quality expects {}, got `{value}`",
            Quality::NAMES
        ))
    })
}

fn pace(value: &str) -> Result<Pace, BenchError> {
    if value == "flat" {
        return Ok(Pace::Flat);
    }
    let hz: f64 = parse("--pace", value)?;
    if hz > 0.0 && hz.is_finite() {
        Ok(Pace::Hz(hz))
    } else {
        Err(BenchError::Usage(format!(
            "--pace expects flat or a positive rate, got `{value}`"
        )))
    }
}

fn options(arguments: impl Iterator<Item = String>) -> Result<Options, BenchError> {
    let mut options = Options {
        scene: "lab".to_owned(),
        sizes: vec![UVec2::new(1280, 720)],
        qualities: vec![Quality::TOP],
        pixel_ratio: 1.0,
        paces: vec![Pace::Flat, Pace::Hz(60.0)],
        seconds: 3.0,
        warmup: 60,
        commands: Vec::new(),
        textures: Vec::new(),
        out: None,
    };
    let mut arguments = arguments;
    while let Some(flag) = arguments.next() {
        let value = arguments
            .next()
            .ok_or_else(|| BenchError::Usage(format!("{flag} needs a value")))?;
        match flag.as_str() {
            "--scene" => options.scene = value,
            "--size" => options.sizes = list(&flag, &value, size)?,
            "--quality" => options.qualities = list(&flag, &value, quality)?,
            "--pixel-ratio" => options.pixel_ratio = parse(&flag, &value)?,
            "--pace" => options.paces = list(&flag, &value, pace)?,
            "--seconds" => options.seconds = parse(&flag, &value)?,
            "--warmup" => options.warmup = parse(&flag, &value)?,
            "--cmd" => {
                let (name, arguments) = value.split_once('=').unwrap_or((&value, ""));
                let arguments = arguments
                    .split(',')
                    .filter(|item| !item.is_empty())
                    .map(|item| parse(&flag, item))
                    .collect::<Result<Vec<f32>, BenchError>>()?;
                options.commands.push((name.to_owned(), arguments));
            }
            "--texture" => {
                let (slot, path) = value.split_once('=').ok_or_else(|| {
                    BenchError::Usage(format!("--texture expects SLOT=PATH, got `{value}`"))
                })?;
                options
                    .textures
                    .push((parse(&flag, slot)?, path.to_owned()));
            }
            "--out" => options.out = Some(PathBuf::from(value)),
            _ => return Err(BenchError::Usage(format!("unknown flag {flag}"))),
        }
    }
    Ok(options)
}

fn percentile(sorted: &[f64], share: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let rank = (share * (sorted.len() - 1) as f64).round() as usize;
    sorted[rank.min(sorted.len() - 1)]
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

#[derive(Debug)]
struct Run {
    size: UVec2,
    quality: Quality,
    scale: f32,
    pace: Pace,
    frames: usize,
    seconds: f64,
    wall_ms: Vec<f64>,
    cpu_ms: Vec<f64>,
    gpu_ms: Vec<f64>,
    passes: Vec<(String, Vec<f64>)>,
    adapter: String,
}

impl Run {
    fn fps(&self) -> f64 {
        self.frames as f64 / self.seconds
    }

    fn json(&self) -> Value {
        let summary = |values: &[f64]| {
            let mut sorted = values.to_vec();
            sorted.sort_by(f64::total_cmp);
            json!({
                "mean": mean(&sorted),
                "p50": percentile(&sorted, 0.5),
                "p95": percentile(&sorted, 0.95),
                "samples": sorted.len(),
            })
        };
        json!({
            "width": self.size.x,
            "height": self.size.y,
            "quality": self.quality.name(),
            "scale": self.scale,
            "pace": self.pace.label(),
            "frames": self.frames,
            "seconds": self.seconds,
            "fps": self.fps(),
            "wallMs": summary(&self.wall_ms),
            "cpuMs": summary(&self.cpu_ms),
            "gpuMs": summary(&self.gpu_ms),
            "passes": self.passes.iter().map(|(name, values)| {
                let mut entry = summary(values);
                entry["name"] = json!(name);
                entry
            }).collect::<Vec<Value>>(),
            "adapter": self.adapter,
        })
    }
}

fn measure(
    options: &Options,
    size: UVec2,
    quality: Quality,
    pace: Pace,
) -> Result<Run, BenchError> {
    let mut headless = Headless::new()?;
    let mut scene = AnyScene::create(&options.scene, &mut headless.init())?;
    for (name, arguments) in &options.commands {
        scene.command(name, arguments)?;
    }
    for (slot, path) in &options.textures {
        scene.bind_texture(headless.assets(), *slot, path)?;
    }
    let scale = scene
        .set_quality(quality)
        .render_scale(options.pixel_ratio, false);
    let target = headless.offscreen(size);
    for _ in 0..options.warmup {
        headless.frame(&mut scene, &target, STEP_SECONDS, scale)?;
    }
    let mut run = Run {
        size,
        quality,
        scale,
        pace,
        frames: 0,
        seconds: 0.0,
        wall_ms: Vec::new(),
        cpu_ms: Vec::new(),
        gpu_ms: Vec::new(),
        passes: headless
            .stats()
            .passes()
            .iter()
            .map(|pass| (pass.name.to_owned(), Vec::new()))
            .collect(),
        adapter: headless.gpu().description(),
    };
    let interval = match pace {
        Pace::Flat => None,
        Pace::Hz(hz) => Some(Duration::from_secs_f64(1.0 / hz)),
    };
    let duration = Duration::from_secs_f64(options.seconds);
    let started = Instant::now();
    let mut deadline = started;
    let mut gpu_seen = headless.stats().gpu_ms.len();
    let mut last_gpu = headless.stats().gpu_ms.latest();
    while started.elapsed() < duration {
        if let Some(interval) = interval {
            deadline += interval;
            let now = Instant::now();
            if deadline > now {
                std::thread::sleep(deadline - now);
            }
        }
        let frame_started = Instant::now();
        let cpu = headless.frame(&mut scene, &target, STEP_SECONDS, scale)?;
        run.wall_ms
            .push(frame_started.elapsed().as_secs_f64() * 1000.0);
        run.cpu_ms.push(cpu);
        run.frames += 1;
        let stats = headless.stats();
        let latest = stats.gpu_ms.latest();
        if stats.gpu_ms.len() != gpu_seen || latest != last_gpu {
            gpu_seen = stats.gpu_ms.len();
            last_gpu = latest;
            if let Some(total) = latest {
                run.gpu_ms.push(f64::from(total));
                for ((_, values), pass) in run.passes.iter_mut().zip(stats.passes()) {
                    if let Some(ms) = pass.ms.latest() {
                        values.push(f64::from(ms));
                    }
                }
            }
        }
    }
    run.seconds = started.elapsed().as_secs_f64();
    Ok(run)
}

fn line(run: &Run) -> String {
    let median = |values: &[f64]| {
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        percentile(&sorted, 0.5)
    };
    let passes = run
        .passes
        .iter()
        .map(|(name, values)| format!("{name} {:.3}", median(values)))
        .collect::<Vec<String>>()
        .join("  ");
    format!(
        "{:>9} {:>7} {:>5.2} {:>6} {:>8.1} {:>8.3} {:>8.3} {:>8.3}  {passes}",
        format!("{}x{}", run.size.x, run.size.y),
        run.quality.name(),
        run.scale,
        run.pace.label(),
        run.fps(),
        median(&run.wall_ms),
        median(&run.cpu_ms),
        median(&run.gpu_ms),
    )
}

fn run() -> Result<(), BenchError> {
    let options = options(std::env::args().skip(1))?;
    let mut stdout = std::io::stdout().lock();
    writeln!(
        stdout,
        "scene {} scenes [{}] seconds {} warmup {}",
        options.scene,
        names().join(","),
        options.seconds,
        options.warmup
    )?;
    writeln!(
        stdout,
        "{:>9} {:>7} {:>5} {:>6} {:>8} {:>8} {:>8} {:>8}  passes (median gpu ms)",
        "size", "quality", "scale", "pace", "fps", "wall p50", "cpu p50", "gpu p50"
    )?;
    let mut runs = Vec::new();
    for &size in &options.sizes {
        for &quality in &options.qualities {
            for &pace in &options.paces {
                let run = measure(&options, size, quality, pace)?;
                writeln!(stdout, "{}", line(&run))?;
                runs.push(run);
            }
        }
    }
    if let Some(path) = &options.out {
        let report = json!({
            "scene": options.scene,
            "seconds": options.seconds,
            "warmup": options.warmup,
            "commands": options.commands.iter().map(|(name, values)| json!({"name": name, "values": values})).collect::<Vec<Value>>(),
            "adapter": runs.first().map(|run| run.adapter.clone()),
            "runs": runs.iter().map(Run::json).collect::<Vec<Value>>(),
        });
        let text = serde_json::to_string_pretty(&report).map_err(std::io::Error::other)?;
        std::fs::write(path, text).map_err(|source| BenchError::Write {
            path: path.display().to_string(),
            source,
        })?;
        writeln!(stdout, "report {}", path.display())?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ignored = writeln!(std::io::stderr(), "zenith-bench: {error}");
            ExitCode::FAILURE
        }
    }
}
