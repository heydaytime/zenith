use std::error::Error;
use std::io::Write;

use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_headless::Headless;
use zenith_nebula::NebulaScene;

const WARMUP_FRAMES: u32 = 120;
const MEASURED_FRAMES: u32 = 120;
const DT: f32 = 1.0 / 60.0;

fn parse_command(text: &str) -> Result<(String, Vec<f32>), Box<dyn Error>> {
    let (name, list) = text.split_once('=').unwrap_or((text, ""));
    let values = list
        .split(',')
        .filter(|item| !item.is_empty())
        .map(str::parse::<f32>)
        .collect::<Result<Vec<f32>, _>>()?;
    Ok((name.to_owned(), values))
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut size = UVec2::new(1920, 1080);
    let mut commands = Vec::new();
    let mut arguments = std::env::args().skip(1);
    while let Some(flag) = arguments.next() {
        let value = arguments.next().ok_or("every flag needs a value")?;
        match flag.as_str() {
            "--size" => {
                let (width, height) = value.split_once('x').ok_or("--size expects WxH")?;
                size = UVec2::new(width.parse()?, height.parse()?);
            }
            "--cmd" => commands.push(parse_command(&value)?),
            _ => return Err(format!("unknown flag {flag}").into()),
        }
    }
    let mut headless = Headless::new()?;
    let mut scene = NebulaScene::new(&mut headless.init())?;
    for (name, values) in &commands {
        scene.command(name, values)?;
    }
    let target = headless.offscreen(size);
    for _ in 0..WARMUP_FRAMES + MEASURED_FRAMES {
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
    let mut stdout = std::io::stdout().lock();
    let mut total = 0.0;
    for pass in headless.stats().passes() {
        let percentiles = pass.ms.percentiles();
        total += percentiles.p50;
        writeln!(
            stdout,
            "{:<16} p50_ms={:.3} p95_ms={:.3}",
            pass.name, percentiles.p50, percentiles.p95
        )?;
    }
    writeln!(stdout, "{:<16} p50_ms={total:.3}", "sum")?;
    Ok(())
}
