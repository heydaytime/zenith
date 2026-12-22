#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;
use std::path::PathBuf;

use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_headless::{Headless, Offscreen, RgbaImage, Tolerance, assert_golden, compare};
use zenith_planet::PlanetScene;

const NIGHT_PAPER: [u8; 3] = [0x10, 0x0E, 0x0B];
const DAY_PAPER: [u8; 3] = [0xF4, 0xF0, 0xE6];
const NIGHT_HALO: [f32; 3] = [1.3, 0.0, 0.5];
const DAY_HALO: [f32; 3] = [0.7, 1.2, 1.0];
const DT: f32 = 1.0 / 60.0;

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn over_paper(image: &RgbaImage, paper: [u8; 3]) -> RgbaImage {
    let mut pixels = Vec::with_capacity(image.pixels.len());
    for pixel in image.pixels.as_chunks::<4>().0 {
        let clear = u16::from(255 - pixel[3]);
        for channel in 0..3 {
            let page = (u16::from(paper[channel]) * clear + 127) / 255;
            pixels.push(u8::try_from((u16::from(pixel[channel]) + page).min(255)).unwrap_or(255));
        }
        pixels.push(255);
    }
    RgbaImage {
        width: image.width,
        height: image.height,
        pixels,
    }
}

fn stage(turn: f32, tilt: f32, zoom: f32, center: [f32; 2], size: UVec2) -> [f32; 8] {
    [
        turn,
        tilt,
        4.7,
        center[0],
        center[1],
        size.y.min(size.x) as f32 * 1.1 * zoom,
        size.x as f32,
        size.y as f32,
    ]
}

fn stage_scene(
    headless: &mut Headless,
    pose: &[f32; 8],
    halo: &[f32; 3],
) -> Result<PlanetScene, Box<dyn Error>> {
    support::planet(
        headless,
        &[("stage", pose), ("sky", &[0.0]), ("halo", halo)],
    )
}

fn run(
    headless: &mut Headless,
    scene: &mut PlanetScene,
    target: &Offscreen,
    steps: &[f32],
) -> Result<RgbaImage, Box<dyn Error>> {
    for dt in steps {
        headless.frame(scene, target, *dt, 1.0)?;
    }
    Ok(headless.read(target)?)
}

#[test]
fn resting_stage_over_night_paper_matches_golden() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let size = UVec2::new(480, 480);
    let target = headless.offscreen(size);
    let pose = stage(-1.83, 0.35, 0.8, [240.0, 240.0], size);
    let mut scene = stage_scene(&mut headless, &pose, &NIGHT_HALO)?;
    let image = run(&mut headless, &mut scene, &target, &[DT; 45])?;
    assert!(scene.ready(), "the Earth textures were still loading");
    let corner = &image.pixels[..4];
    assert_eq!(corner, &[0, 0, 0, 0], "space must be transparent");
    let middle = ((240 * 480 + 240) * 4 + 3) as usize;
    assert_eq!(image.pixels[middle], 255, "the disc must be opaque");
    assert_golden(
        &golden_dir(),
        "planet-stage-night",
        &over_paper(&image, NIGHT_PAPER),
        Tolerance::default(),
    )?;
    Ok(())
}

#[test]
fn off_centre_zoomed_stage_over_day_paper_matches_golden() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let size = UVec2::new(640, 360);
    let target = headless.offscreen(size);
    let pose = stage(-2.2, 0.75, 1.6, [470.0, 250.0], size);
    let mut scene = stage_scene(&mut headless, &pose, &DAY_HALO)?;
    let image = run(&mut headless, &mut scene, &target, &[DT; 45])?;
    assert!(scene.ready(), "the Earth textures were still loading");
    assert_golden(
        &golden_dir(),
        "planet-stage-day",
        &over_paper(&image, DAY_PAPER),
        Tolerance::default(),
    )?;
    Ok(())
}

#[test]
fn a_slow_turn_leaves_no_ghost_and_a_still_stage_converges() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let size = UVec2::new(480, 480);
    let target = headless.offscreen(size);
    let start = stage(-1.6, 0.3, 1.5, [330.0, 150.0], size);
    let mut scene = stage_scene(&mut headless, &start, &NIGHT_HALO)?;
    run(&mut headless, &mut scene, &target, &[DT; 30])?;
    let mut pose = start;
    for _ in 0..60 {
        pose[0] += 0.003;
        scene.command("stage", &pose)?;
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
    let moving = headless.read(&target)?;
    let mut still = stage_scene(&mut headless, &pose, &NIGHT_HALO)?;
    let settled = run(&mut headless, &mut still, &target, &[DT; 60])?;
    let (turned, _) = compare(
        &over_paper(&moving, NIGHT_PAPER),
        &over_paper(&settled, NIGHT_PAPER),
        16,
    );
    assert!(
        turned.mean_error < 3.0 && turned.differing_share < 0.03,
        "the turning globe departs from the settled one: {turned:?}"
    );
    let on_demand = [0.25, 0.0, 0.0, 1.5, DT, DT, DT, DT, DT, DT, DT, DT];
    let first = run(&mut headless, &mut still, &target, &on_demand)?;
    let second = run(&mut headless, &mut still, &target, &[DT; 8])?;
    let (shimmer, _) = compare(&first, &second, 4);
    assert!(
        shimmer.mean_error < 0.5 && shimmer.differing_share < 0.001,
        "a still stage keeps changing: {shimmer:?}"
    );
    Ok(())
}

#[test]
fn a_stage_shows_before_it_streams_and_settles_until_it_moves() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let size = UVec2::new(320, 320);
    let target = headless.offscreen(size);
    let mut pose = stage(-1.83, 0.35, 0.8, [160.0, 160.0], size);
    let mut scene = stage_scene(&mut headless, &pose, &NIGHT_HALO)?;
    scene.command("imagery", &[1.0])?;
    scene.command("budget", &[96.0])?;
    scene.command("drift", &[1.0])?;
    let mut presentable = None;
    let mut ready = None;
    let mut settled = None;
    for frame in 0..240 {
        headless.frame(&mut scene, &target, DT, 1.0)?;
        if presentable.is_none() && scene.presentable() {
            presentable = Some(frame);
        }
        if ready.is_none() && scene.ready() {
            ready = Some(frame);
        }
        if scene.settled() {
            settled = Some(frame);
            break;
        }
    }
    let (Some(presentable), Some(ready), Some(settled)) = (presentable, ready, settled) else {
        return Err(format!(
            "presentable {presentable:?}, ready {ready:?}, settled {settled:?} within 240 frames"
        )
        .into());
    };
    assert!(
        presentable < ready && ready < settled,
        "presentable at {presentable}, ready at {ready}, settled at {settled}"
    );
    headless.frame(&mut scene, &target, DT, 1.0)?;
    assert!(scene.settled(), "a still stage stopped being settled");
    pose[0] += 0.001;
    scene.command("stage", &pose)?;
    headless.frame(&mut scene, &target, DT, 1.0)?;
    assert!(!scene.settled(), "a moved stage stayed settled");
    Ok(())
}
