#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;
use std::path::PathBuf;

#[path = "../../tests/allocations.rs"]
mod allocations;
use allocations::Census;
use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_diorama::SHEET_VALUES;
use zenith_headless::Headless;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const WARMUP_FRAMES: u32 = 60;
const MEASURED_FRAMES: u32 = 120;
const DT: f32 = 1.0 / 60.0;

#[test]
fn a_moving_camera_over_moving_sheets_makes_no_zenith_heap_allocations()
-> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::printed(&mut headless)?;
    let target = headless.offscreen(UVec2::new(640, 360));
    let mut sheets = support::values(&support::sheets());
    let mut play = |headless: &mut Headless, frame: u32| -> Result<(), Box<dyn Error>> {
        let clock = frame as f32 * DT;
        let (moving, _) = sheets.as_chunks_mut::<SHEET_VALUES>();
        for sheet in &mut moving[1..] {
            sheet[8] += 0.2;
        }
        scene.command("look", &[0.1 * clock.sin(), 0.0, 0.0, 0.0, clock])?;
        scene.command("sheets", &sheets)?;
        headless.frame(&mut scene, &target, DT, 1.0)?;
        Ok(())
    };
    for frame in 0..WARMUP_FRAMES {
        play(&mut headless, frame)?;
    }
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let profile_path = directory.join("diorama-frames-heap.json");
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
