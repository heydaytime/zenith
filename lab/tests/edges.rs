#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;

use zenith_core::ZenithError;
use zenith_core::glam::UVec2;
use zenith_core::graph::GraphError;
use zenith_core::scene::Scene;
use zenith_core::texture::memory::MemoryCategory;
use zenith_headless::{Headless, HeadlessError};
use zenith_lab::LabScene;

const DT: f32 = 1.0 / 60.0;

#[test]
fn a_zero_sized_output_renders_one_pixel() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = LabScene::new(&mut headless.init())?;
    let target = headless.offscreen(UVec2::ZERO);
    headless.frame(&mut scene, &target, DT, 1.0)?;
    let image = headless.read(&target)?;
    assert_eq!((image.width, image.height), (1, 1));
    Ok(())
}

#[test]
fn the_maximum_texture_width_renders_and_one_more_texel_fails() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let max = headless.gpu().limits().max_texture_dimension_2d;
    let mut scene = LabScene::new(&mut headless.init())?;
    let widest = headless.offscreen(UVec2::new(max, 8));
    headless.frame(&mut scene, &widest, DT, 1.0)?;
    let too_wide = headless.offscreen(UVec2::new(max + 1, 8));
    match headless.frame(&mut scene, &too_wide, DT, 1.0) {
        Err(HeadlessError::Zenith(ZenithError::Graph(GraphError::TargetTooLarge {
            width,
            max: limit,
            ..
        }))) => {
            assert_eq!((width, limit), (max + 1, max));
            Ok(())
        }
        other => Err(format!("expected TargetTooLarge, got {other:?}").into()),
    }
}

#[test]
fn lab_render_targets_fit_the_memoryless_budget() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = LabScene::new(&mut headless.init())?;
    let target = headless.offscreen(UVec2::new(1280, 720));
    let output = headless
        .gpu()
        .memory()
        .report()
        .bytes(MemoryCategory::RenderTargets);
    headless.frame(&mut scene, &target, DT, 1.0)?;
    let graph = headless
        .gpu()
        .memory()
        .report()
        .bytes(MemoryCategory::RenderTargets)
        - output;
    let msaa_bytes = 1280 * 720 * 4 * 4;
    if headless.gpu().memoryless_attachments() {
        assert!(graph < msaa_bytes, "graph targets take {graph} bytes");
    } else {
        assert!(graph > 2 * msaa_bytes, "graph targets take {graph} bytes");
    }
    Ok(())
}

#[test]
fn unknown_commands_and_queries_name_the_scene() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = LabScene::new(&mut headless.init())?;
    assert!(matches!(
        scene.command("warp", &[]),
        Err(ZenithError::UnknownCommand { scene: "lab", command }) if command == "warp"
    ));
    assert!(matches!(
        scene.query("mass", &mut [0.0]),
        Err(ZenithError::UnknownQuery { scene: "lab", query }) if query == "mass"
    ));
    Ok(())
}
