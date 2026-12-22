#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;

#[path = "../../tests/allocations.rs"]
mod allocations;
use allocations::Census;
use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_forge::ForgeScene;
use zenith_headless::Headless;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const WARMUP_FRAMES: u32 = 240;
const MEASURED_FRAMES: u32 = 120;
const DT: f32 = 1.0 / 60.0;

fn census_of_forge_frames(name: &str, commands: &[(&str, &[f32])]) -> Result<(), Box<dyn Error>> {
    common::require_assets()?;
    let mut headless = Headless::new()?;
    let mut scene = ForgeScene::new(&mut headless.init())?;
    for (command, arguments) in commands {
        scene.command(command, arguments)?;
    }
    let target = headless.offscreen(UVec2::new(640, 360));
    for _ in 0..WARMUP_FRAMES {
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
    let mut ready = [0.0];
    scene.query("ready", &mut ready)?;
    assert_eq!(
        ready,
        [1.0],
        "the forge should finish loading during warm-up"
    );
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let profile_path = directory.join(format!("{name}-heap.json"));
    let profiler = dhat::Profiler::builder()
        .file_name(&profile_path)
        .trim_backtraces(None)
        .build();
    for _ in 0..MEASURED_FRAMES {
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
    let stats = dhat::HeapStats::get();
    drop(profiler);
    let census = Census::from_profile(&serde_json::from_slice(&std::fs::read(&profile_path)?)?)?;
    let per_frame: BTreeMap<&str, f64> = census
        .blocks_by_owner
        .iter()
        .map(|(owner, blocks)| (owner.as_str(), *blocks as f64 / f64::from(MEASURED_FRAMES)))
        .collect();
    let report = serde_json::json!({
        "frames": MEASURED_FRAMES,
        "total_blocks": stats.total_blocks,
        "blocks_per_frame": stats.total_blocks as f64 / f64::from(MEASURED_FRAMES),
        "zenith_blocks_per_frame": census.zenith_blocks() as f64 / f64::from(MEASURED_FRAMES),
        "blocks_per_frame_by_owner": per_frame,
    });
    std::fs::write(
        directory.join(format!("{name}-alloc.json")),
        serde_json::to_vec_pretty(&report)?,
    )?;
    assert_eq!(
        census.zenith_blocks(),
        0,
        "zenith allocated during steady-state {name} frames:\n{}",
        census.zenith_sites.join("\n")
    );
    Ok(())
}

#[test]
fn steady_state_forge_frames_make_no_zenith_heap_allocations() -> Result<(), Box<dyn Error>> {
    census_of_forge_frames("forge-frames", &[])?;
    census_of_forge_frames(
        "forge-dof-frames",
        &[("dof", &[1.0]), ("lights", &[1024.0])],
    )
}
