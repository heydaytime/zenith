use std::error::Error;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_headless::Headless;
use zenith_planet::PlanetScene;

const USAGE: &str = "usage: reel [--readme FILE] [--size WxH] [--fps N] [--duration SECONDS] [--at T1,T2,...] [--prefix PATH] [--cmd TIME:NAME=A,B]... [--budget MB]";

#[derive(Debug)]
struct Event {
    time: f64,
    name: String,
    arguments: Vec<f32>,
}

#[derive(Debug)]
struct Options {
    readme: Option<PathBuf>,
    size: UVec2,
    fps: f64,
    duration: Option<f64>,
    at: Vec<f64>,
    prefix: String,
    events: Vec<Event>,
}

fn command(text: &str) -> Result<(String, Vec<f32>), Box<dyn Error>> {
    let (name, rest) = text.split_once('=').unwrap_or((text, ""));
    let arguments = rest
        .split(',')
        .filter(|part| !part.trim().is_empty())
        .map(|part| part.trim().parse::<f32>())
        .collect::<Result<Vec<_>, _>>()?;
    Ok((name.trim().to_owned(), arguments))
}

fn readme_events(path: &PathBuf) -> Result<Vec<Event>, Box<dyn Error>> {
    let text = std::fs::read_to_string(path)?;
    let section = text
        .split("\n## ")
        .find(|section| section.starts_with("Showreel"))
        .ok_or("the README has no Showreel section")?;
    let mut events = Vec::new();
    for line in section.lines().filter(|line| line.starts_with('|')) {
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        let [time, text, ..] = cells[..] else {
            continue;
        };
        let Ok(time) = time.parse::<f64>() else {
            continue;
        };
        let (name, arguments) = command(text.trim_matches('`'))?;
        events.push(Event {
            time,
            name,
            arguments,
        });
    }
    Ok(events)
}

fn options() -> Result<Options, Box<dyn Error>> {
    let mut options = Options {
        readme: None,
        size: UVec2::new(1920, 1080),
        fps: 60.0,
        duration: None,
        at: Vec::new(),
        prefix: "reports/planet2-reel".to_owned(),
        events: Vec::new(),
    };
    let mut arguments = std::env::args().skip(1);
    while let Some(flag) = arguments.next() {
        let value = arguments.next().ok_or(USAGE)?;
        match flag.as_str() {
            "--readme" => options.readme = Some(PathBuf::from(value)),
            "--size" => {
                let (width, height) = value.split_once('x').ok_or(USAGE)?;
                options.size = UVec2::new(width.parse()?, height.parse()?);
            }
            "--fps" => options.fps = value.parse()?,
            "--duration" => options.duration = Some(value.parse()?),
            "--at" => {
                options.at = value.split(',').map(str::parse).collect::<Result<_, _>>()?;
            }
            "--prefix" => options.prefix = value,
            "--cmd" => {
                let (time, text) = value.split_once(':').ok_or(USAGE)?;
                let (name, arguments) = command(text)?;
                options.events.push(Event {
                    time: time.parse()?,
                    name,
                    arguments,
                });
            }
            "--budget" => {
                options.events.push(Event {
                    time: 0.0,
                    name: "budget".to_owned(),
                    arguments: vec![value.parse()?],
                });
            }
            _ => return Err(USAGE.into()),
        }
    }
    if let Some(path) = &options.readme {
        options.events.extend(readme_events(path)?);
    }
    options.events.sort_by(|a, b| a.time.total_cmp(&b.time));
    Ok(options)
}

fn run() -> Result<(), Box<dyn Error>> {
    let options = options()?;
    let mut out = std::io::stdout().lock();
    let mut headless = Headless::new()?;
    let mut scene = PlanetScene::new(&mut headless.init())?;
    scene.command("drift", &[0.0])?;
    let target = headless.offscreen(options.size);
    let last = options.events.last().map_or(0.0, |event| event.time);
    let duration = options.duration.unwrap_or(last + 3.0);
    let frames = (duration * options.fps).ceil() as u64;
    let dt = (1.0 / options.fps) as f32;
    let mut next_event = 0;
    let mut next_shot = 0;
    let mut stream = [0.0_f32; 12];
    let mut peak_resident = 0.0_f32;
    let mut peak_gpu = (0.0_f32, 0.0);
    let mut worst_missing = (0.0_f32, 0.0);
    let mut over_budget = 0;
    let mut previous_second = -1;
    for frame in 0..frames {
        let time = frame as f64 / options.fps;
        while let Some(event) = options.events.get(next_event)
            && event.time <= time + 1e-9
        {
            scene.command(&event.name, &event.arguments)?;
            next_event += 1;
        }
        headless.frame(&mut scene, &target, dt, 1.0)?;
        scene.query("stream", &mut stream)?;
        let gpu = headless.stats().gpu_ms.latest().unwrap_or(0.0);
        if frame > 10 && gpu > peak_gpu.0 {
            peak_gpu = (gpu, time);
        }
        peak_resident = peak_resident.max(stream[4]);
        if stream[5] > stream[6] {
            over_budget += 1;
        }
        let settled = time > 1.0 && stream[2] == 0.0;
        if settled && stream[3] > worst_missing.0 {
            worst_missing = (stream[3], time);
        }
        let second = time.floor() as i64;
        if second != previous_second {
            previous_second = second;
            let mut camera = [0.0_f32; 5];
            scene.query("camera", &mut camera)?;
            writeln!(
                out,
                "t={time:5.2} camera={:.2},{:.2},{:.0}km resident={}/{} loading={} missing={} resident_mb={:.0} gpu_mb={:.0} budget_mb={:.0} base={}/{} bias={} ready={} gpu_ms={gpu:.2}",
                camera[0],
                camera[1],
                camera[2],
                stream[0],
                stream[1],
                stream[2],
                stream[3],
                stream[4],
                stream[5],
                stream[6],
                stream[7],
                stream[8],
                stream[11],
                scene.ready(),
            )?;
        }
        while let Some(at) = options.at.get(next_shot)
            && *at <= time + 1e-9
        {
            let path = PathBuf::from(format!("{}-{at:05.1}.png", options.prefix));
            headless.read(&target)?.save_png(&path)?;
            writeln!(out, "shot t={time:.2} -> {}", path.display())?;
            next_shot += 1;
        }
    }
    writeln!(
        out,
        "frames={frames} peak_resident_mb={peak_resident:.1} budget_mb={:.0} gpu_mb={:.1} over_budget_frames={over_budget} peak_gpu_ms={:.2}@{:.2}s worst_missing_after_loads={}@{:.2}s",
        stream[6], stream[5], peak_gpu.0, peak_gpu.1, worst_missing.0, worst_missing.1
    )?;
    for pass in headless.stats().passes() {
        writeln!(out, "gpu {} mean_ms={:.3}", pass.name, pass.ms.mean())?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ignored = writeln!(std::io::stderr(), "reel: {error}");
            ExitCode::FAILURE
        }
    }
}
