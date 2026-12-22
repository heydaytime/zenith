#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;
use std::f32::consts::{FRAC_1_SQRT_2, PI};

use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_core::texture::memory::MemoryCategory;
use zenith_headless::{Headless, Offscreen};
use zenith_magazine::MagazineScene;

const DT: f32 = 1.0 / 60.0;
const LEAVES: u32 = 16;
const IDLE_GRAPH_BYTES: u64 = 64 * 1024;

const HELD: [(&str, &[f32]); 4] = [
    ("focus", &[8.0]),
    ("cover", &[0.0]),
    (
        "camera",
        &[0.0, 4.84, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 24.0],
    ),
    ("book", &[0.0, 1.05, 0.0, -0.7, 0.1, 0.1, 0.7, 1.0]),
];

const OPEN: [(&str, &[f32]); 4] = [
    ("focus", &[0.0]),
    ("cover", &[PI]),
    (
        "camera",
        &[0.0, 2.7, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 24.0],
    ),
    (
        "book",
        &[
            0.375,
            0.041_25,
            0.0,
            -FRAC_1_SQRT_2,
            0.0,
            0.0,
            FRAC_1_SQRT_2,
            1.0,
        ],
    ),
];

fn render_pipelines(headless: &Headless) -> isize {
    wgpu::Device::get_internal_counters(&headless.gpu().device)
        .hal
        .render_pipelines
        .read()
}

fn targets(headless: &Headless) -> u64 {
    headless
        .gpu()
        .memory()
        .report()
        .bytes(MemoryCategory::RenderTargets)
}

fn show(
    headless: &mut Headless,
    scene: &mut MagazineScene,
    target: &Offscreen,
    pose: &[(&str, &[f32])],
) -> Result<(), Box<dyn Error>> {
    support::command(scene, pose)?;
    headless.frame(scene, target, DT, 1.0)?;
    Ok(())
}

fn triangles(headless: &Headless) -> Result<f32, Box<dyn Error>> {
    headless
        .stats()
        .triangles
        .latest()
        .ok_or_else(|| "no frame recorded triangles".into())
}

#[test]
fn switching_depth_of_field_keeps_both_graphs_compiled_and_one_set_of_targets()
-> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::printed(&mut headless, LEAVES)?;
    let target = headless.offscreen(UVec2::new(640, 360));
    show(&mut headless, &mut scene, &target, &HELD)?;
    let held_pipelines = render_pipelines(&headless);
    let held_targets = targets(&headless);
    show(&mut headless, &mut scene, &target, &OPEN)?;
    let both = render_pipelines(&headless);
    let open_targets = targets(&headless);
    assert!(
        both > held_pipelines,
        "{both} live after opening, {held_pipelines} held"
    );
    for _ in 0..2 {
        show(&mut headless, &mut scene, &target, &HELD)?;
        assert_eq!(render_pipelines(&headless), both);
        assert!(targets(&headless) <= held_targets + IDLE_GRAPH_BYTES);
        show(&mut headless, &mut scene, &target, &OPEN)?;
        assert_eq!(render_pipelines(&headless), both);
        assert!(targets(&headless) <= open_targets + IDLE_GRAPH_BYTES);
    }
    Ok(())
}

#[test]
fn a_still_book_draws_its_shadow_only_when_it_moves() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::printed(&mut headless, LEAVES)?;
    let target = headless.offscreen(UVec2::new(320, 180));
    show(&mut headless, &mut scene, &target, &OPEN)?;
    let first = triangles(&headless)?;
    headless.frame(&mut scene, &target, DT, 1.0)?;
    let still = triangles(&headless)?;
    assert!(
        still < first,
        "{still} triangles still, {first} on the first frame"
    );
    scene.command("leaf", &[0.0, 1.2])?;
    headless.frame(&mut scene, &target, DT, 1.0)?;
    let moving = triangles(&headless)?;
    headless.frame(&mut scene, &target, DT, 1.0)?;
    assert!(triangles(&headless)? < moving);
    scene.command("env", &[1.6, 40.0])?;
    headless.frame(&mut scene, &target, DT, 1.0)?;
    let relit = triangles(&headless)?;
    headless.frame(&mut scene, &target, DT, 1.0)?;
    assert!(triangles(&headless)? < relit);
    Ok(())
}
