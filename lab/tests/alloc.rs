#![cfg(not(target_arch = "wasm32"))]

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;

#[path = "../../tests/allocations.rs"]
mod allocations;
use allocations::Census;
use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_headless::Headless;
use zenith_lab::LabScene;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const WARMUP_FRAMES: u32 = 240;
const MEASURED_FRAMES: u32 = 120;
const DT: f32 = 1.0 / 60.0;

const ALL_EFFECTS: [&str; 8] = [
    "props",
    "taa",
    "dof",
    "exposure",
    "ao",
    "ao_composite",
    "upscale",
    "motion_blur",
];

fn census_of_lab_frames(name: &str, effects: &[&str]) -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = LabScene::new(&mut headless.init())?;
    for effect in effects {
        scene.command(effect, &[1.0])?;
    }
    let target = headless.offscreen(UVec2::new(640, 360));
    for _ in 0..WARMUP_FRAMES {
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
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
fn steady_state_lab_frames_make_no_zenith_heap_allocations() -> Result<(), Box<dyn Error>> {
    census_of_lab_frames("lab-frames", &[])?;
    census_of_lab_frames("lab-effects-frames", &ALL_EFFECTS)
}
