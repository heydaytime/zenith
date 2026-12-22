#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;
use std::path::PathBuf;

#[path = "../../tests/allocations.rs"]
mod allocations;
use allocations::Census;
use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_headless::Headless;
use zenith_nebula::NebulaScene;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const WARMUP_FRAMES: u32 = 120;
const MEASURED_FRAMES: u32 = 120;
const DT: f32 = 1.0 / 60.0;

#[test]
fn steady_state_nebula_frames_make_no_zenith_heap_allocations() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = NebulaScene::new(&mut headless.init())?;
    scene.command("count", &[262_144.0])?;
    scene.command("cycle", &[0.5])?;
    scene.command("morph", &[0.5])?;
    scene.command("trails", &[0.8])?;
    scene.command("pointer", &[0.6, 0.4, 1.0])?;
    let target = headless.offscreen(UVec2::new(640, 360));
    for _ in 0..WARMUP_FRAMES {
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let profile_path = directory.join("nebula-frames-heap.json");
    let profiler = dhat::Profiler::builder()
        .file_name(&profile_path)
        .trim_backtraces(None)
        .build();
    for frame in 0..MEASURED_FRAMES {
        if frame % 30 == 0 {
            scene.command("burst", &[1.0])?;
        }
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
    drop(profiler);
    let census = Census::from_profile(&serde_json::from_slice(&std::fs::read(&profile_path)?)?)?;
    assert_eq!(
        census.zenith_blocks(),
        0,
        "zenith allocated during steady-state nebula frames:\n{}",
        census.zenith_sites.join("\n")
    );
    Ok(())
}
