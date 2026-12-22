#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;
use std::path::PathBuf;

#[path = "../../tests/allocations.rs"]
mod allocations;
use allocations::Census;
use zenith_atlas::AtlasScene;
use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_headless::Headless;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const WARMUP_FRAMES: u32 = 300;
const MEASURED_FRAMES: u32 = 120;
const DT: f32 = 1.0 / 60.0;

#[test]
fn a_still_camera_over_a_full_pool_makes_no_zenith_heap_allocations() -> Result<(), Box<dyn Error>>
{
    let mut headless = Headless::new()?;
    let mut scene = AtlasScene::with_budget(&mut headless.init(), 64 << 20)?;
    scene.command("view", &[7.5, 46.5, 7.2])?;
    scene.command("blend", &[1.0])?;
    let target = headless.offscreen(UVec2::new(640, 360));
    for _ in 0..WARMUP_FRAMES {
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
    let warm = scene.stats();
    assert_eq!(
        warm.cache.resident, warm.cache.pages,
        "the pool is not full"
    );
    assert!(
        warm.cache.evicted > 0,
        "the pool never filled: {:?}",
        warm.cache
    );
    assert_eq!(
        warm.cache.loading, 0,
        "the view is still loading: {:?}",
        warm.cache
    );
    assert_eq!(warm.base_tiles, warm.base_total);
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let profile_path = directory.join("atlas-frames-heap.json");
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
    let report = serde_json::json!({
        "frames": MEASURED_FRAMES,
        "total_blocks": stats.total_blocks,
        "zenith_blocks_per_frame": census.zenith_blocks() as f64 / f64::from(MEASURED_FRAMES),
        "blocks_by_owner": census.blocks_by_owner,
    });
    std::fs::write(
        directory.join("atlas-frames-alloc.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    assert_eq!(scene.stats().cache.loaded, warm.cache.loaded);
    assert_eq!(
        census.zenith_blocks(),
        0,
        "zenith allocated during steady-state frames:\n{}",
        census.zenith_sites.join("\n")
    );
    Ok(())
}
