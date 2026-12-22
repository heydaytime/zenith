#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;
use std::path::PathBuf;

#[path = "../../tests/allocations.rs"]
mod allocations;
use allocations::Census;
use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_headless::Headless;
use zenith_library::VOLUME_VALUES;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const WARMUP_FRAMES: u32 = 60;
const MEASURED_FRAMES: u32 = 120;
const DT: f32 = 1.0 / 60.0;

#[test]
fn a_running_row_makes_no_zenith_heap_allocations() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::printed(&mut headless)?;
    let target = headless.offscreen(UVec2::new(640, 360));
    let mut books = support::values(&support::row(1.0));
    let mut play = |headless: &mut Headless, frame: u32| -> Result<(), Box<dyn Error>> {
        let clock = frame as f32 * DT;
        let (volumes, _) = books.as_chunks_mut::<VOLUME_VALUES>();
        for volume in volumes {
            volume[1] -= 0.002;
            volume[4] = -0.8 + 0.7 * clock.sin();
        }
        scene.command("stage", &support::NIGHT)?;
        scene.command("volumes", &books)?;
        headless.frame(&mut scene, &target, DT, 1.0)?;
        Ok(())
    };
    for frame in 0..WARMUP_FRAMES {
        play(&mut headless, frame)?;
    }
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let profile_path = directory.join("library-frames-heap.json");
    let profiler = dhat::Profiler::builder()
        .file_name(&profile_path)
        .trim_backtraces(None)
        .build();
    for frame in 0..MEASURED_FRAMES {
        play(&mut headless, WARMUP_FRAMES + frame)?;
    }
    drop(profiler);
    let census = Census::from_profile(&serde_json::from_slice(&std::fs::read(&profile_path)?)?)?;
    assert_eq!(
        census.zenith_blocks(),
        0,
        "zenith allocated during steady-state frames:\n{}",
        census.zenith_sites.join("\n")
    );
    Ok(())
}
