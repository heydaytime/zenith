#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::error::Error;

use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_core::wgpu;
use zenith_forge::ForgeScene;
use zenith_headless::{Headless, RenderSpec};
use zenith_pbr::clusters::{reference_masks, words_for};

fn read_masks(headless: &Headless, scene: &ForgeScene) -> Result<Vec<u32>, Box<dyn Error>> {
    let gpu = headless.gpu();
    let source = scene.pbr().cluster_masks();
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test.cluster_masks"),
        size: source.size(),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    encoder.copy_buffer_to_buffer(source, 0, &readback, 0, source.size());
    gpu.queue.submit([encoder.finish()]);
    let (sender, receiver) = std::sync::mpsc::channel();
    readback.map_async(wgpu::MapMode::Read, .., move |result| {
        let _ignored = sender.send(result);
    });
    gpu.wait_idle()?;
    receiver.recv()??;
    let words = bytemuck::cast_slice::<u8, u32>(&readback.get_mapped_range(..)?).to_vec();
    Ok(words)
}

#[test]
fn gpu_cluster_masks_match_the_cpu_reference() -> Result<(), Box<dyn Error>> {
    common::require_assets()?;
    let mut headless = Headless::new()?;
    let mut scene = ForgeScene::new(&mut headless.init())?;
    scene.command("taa", &[0.0])?;
    scene.command("lights", &[1024.0])?;
    scene.command("view", &[0.0])?;
    let size = UVec2::new(640, 360);
    headless.render(&mut scene, &RenderSpec::new(size.x, size.y, 4, 1.0 / 60.0))?;
    let gpu_masks = read_masks(&headless, &scene)?;
    let pbr = scene.pbr();
    let camera = scene.camera();
    let inv_proj = camera.projection(size).inverse();
    let view = camera.view();
    let words = words_for(pbr.config().max_lights);
    let outer = reference_masks(
        &inv_proj,
        &view,
        pbr.cluster_depth,
        &pbr.lights,
        words,
        0.02,
    );
    let inner = reference_masks(
        &inv_proj,
        &view,
        pbr.cluster_depth,
        &pbr.lights,
        words,
        -0.02,
    );
    assert_eq!(gpu_masks.len(), outer.len());
    let assigned: u32 = gpu_masks.iter().map(|word| word.count_ones()).sum();
    assert!(
        assigned > 2000,
        "only {assigned} light-cluster pairs were assigned"
    );
    for (index, ((gpu, outer), inner)) in gpu_masks.iter().zip(&outer).zip(&inner).enumerate() {
        let cluster = index as u32 / words;
        assert_eq!(
            gpu & !outer,
            0,
            "cluster {cluster} holds lights the reference rejects"
        );
        assert_eq!(
            inner & !gpu,
            0,
            "cluster {cluster} misses lights the reference accepts"
        );
    }
    Ok(())
}
