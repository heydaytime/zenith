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

mod support;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const WARMUP_FRAMES: u32 = 240;
const MEASURED_FRAMES: u32 = 120;
const DT: f32 = 1.0 / 60.0;

#[test]
fn steady_state_planet_frames_make_no_zenith_heap_allocations() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::planet(
        &mut headless,
        &[
            ("detail", &[1.0]),
            ("imagery", &[1.0]),
            ("budget", &[64.0]),
            ("view", &[25.2, -79.6, 420.0, 180.0, 58.0]),
        ],
    )?;
    let target = headless.offscreen(UVec2::new(640, 360));
    for _ in 0..WARMUP_FRAMES {
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
    let pool = scene.stream().stats().cache;
    assert!(
        scene.ready(),
        "the scene was still loading after the warm-up"
    );
    assert_eq!(
        pool.resident, pool.pages,
        "the warm-up did not fill the page pool: {pool:?}"
    );
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let profile_path = directory.join("planet-frames-heap.json");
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
        directory.join("planet-frames-alloc.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    assert_eq!(
        census.zenith_blocks(),
        0,
        "zenith allocated during steady-state frames:\n{}",
        census.zenith_sites.join("\n")
    );
    Ok(())
}
