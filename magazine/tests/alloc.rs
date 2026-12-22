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
use zenith_magazine::MagazineScene;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const WARMUP_FRAMES: u32 = 240;
const MEASURED_FRAMES: u32 = 120;
const DT: f32 = 1.0 / 60.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Motion {
    Still,
    Turning,
    Reprinting,
}

fn census(name: &str, commands: &[(&str, &[f32])], motion: Motion) -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::printed(&mut headless, 16)?;
    support::command(&mut scene, commands)?;
    let target = headless.offscreen(UVec2::new(640, 360));
    let gpu = headless.gpu().clone();
    let print = scene.bound_texture(2)?;
    let turn = |scene: &mut MagazineScene,
                headless: &mut Headless,
                frame: u32|
     -> Result<(), Box<dyn Error>> {
        if motion == Motion::Reprinting {
            headless.assets().rewrite_texture(&gpu, print, |_| ())?;
        }
        if motion == Motion::Turning {
            let phase = (frame % 120) as f32 / 120.0;
            scene.command(
                "leaf",
                &[4.0, phase * std::f32::consts::PI, 1.2 * (1.0 - phase), 0.5],
            )?;
            scene.command("camera", &[0.2 * phase, 2.1, 1.55, 0.0, 0.0, 0.05, 30.0])?;
        }
        Ok(())
    };
    for frame in 0..WARMUP_FRAMES {
        turn(&mut scene, &mut headless, frame)?;
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
    assert!(
        scene.ready(),
        "the magazine should finish loading during warm-up"
    );
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let profile_path = directory.join(format!("{name}-heap.json"));
    let profiler = dhat::Profiler::builder()
        .file_name(&profile_path)
        .trim_backtraces(None)
        .build();
    for frame in 0..MEASURED_FRAMES {
        turn(&mut scene, &mut headless, frame)?;
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
    drop(profiler);
    let census = Census::from_profile(&serde_json::from_slice(&std::fs::read(&profile_path)?)?)?;
    assert_eq!(
        census.zenith_blocks(),
        0,
        "zenith allocated during steady-state {name} frames:
{}",
        census.zenith_sites.join(
            "
"
        )
    );
    Ok(())
}

#[test]
fn steady_state_magazine_frames_make_no_zenith_heap_allocations() -> Result<(), Box<dyn Error>> {
    census("magazine-still", &[], Motion::Still)?;
    census("magazine-reprinting", &[], Motion::Reprinting)?;
    census(
        "magazine-turning",
        &[
            ("cover", &[std::f32::consts::PI]),
            ("leaf", &[0.0, std::f32::consts::PI]),
        ],
        Motion::Turning,
    )
}
