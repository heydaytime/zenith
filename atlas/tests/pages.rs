#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;

use zenith_atlas::{AtlasScene, PAGE_ROOT};
use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_core::wgpu;
use zenith_headless::{Headless, default_asset_root};
use zenith_stream::{PageCodec, PageDecoder, PageGeometry};

const BAKED: [f32; 6] = [86_400.0, 10.0, 48.0, 4.0, 4.0, 2.0];

fn read_mip(
    gpu: &zenith_core::Gpu,
    texture: &wgpu::Texture,
    codec: PageCodec,
    mip: u32,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let size = texture
        .size()
        .mip_level_size(mip, wgpu::TextureDimension::D2)
        .physical_size(codec.format());
    let row = size.width / 4 * codec.block_bytes();
    let padded =
        row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let rows = size.height / 4;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("pages.readback"),
        size: u64::from(padded * rows),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: mip,
            origin: wgpu::Origin3d { x: 0, y: 0, z: 1 },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(rows),
            },
        },
        wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit(std::iter::once(encoder.finish()));
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |result| {
        let _ignored = sender.send(result);
    });
    gpu.wait_idle()?;
    receiver.recv()??;
    let mapped = buffer.get_mapped_range(..)?;
    let mut bytes = Vec::with_capacity((row * rows) as usize);
    for line in mapped.chunks(padded as usize) {
        bytes.extend_from_slice(&line[..row as usize]);
    }
    Ok(bytes)
}

#[test]
fn baked_pages_upload_every_level_byte_for_byte() -> Result<(), Box<dyn Error>> {
    let headless = Headless::new()?;
    let gpu = headless.gpu();
    let codec = PageCodec::pick(gpu.features()).ok_or("this device grants no compressed format")?;
    let geometry = PageGeometry::new(900, 4, 3)?;
    let path = default_asset_root()
        .join(PAGE_ROOT)
        .join(codec.name())
        .join("86400/11-49.ktx2");
    let bytes = std::fs::read(&path)
        .map_err(|error| format!("{}: {error}; run zenith-bake pages", path.display()))?;
    let mut decoder = PageDecoder::default();
    decoder.decode("11-49.ktx2", &bytes, codec, geometry)?;
    let page = geometry.page_px();
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("pages.pool"),
        size: wgpu::Extent3d {
            width: page,
            height: page,
            depth_or_array_layers: 2,
        },
        mip_level_count: geometry.mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: codec.format(),
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    decoder.upload(&gpu.queue, &texture, 1, codec);
    for mip in 0..geometry.mips {
        let read = read_mip(gpu, &texture, codec, mip)?;
        let level = decoder.level(mip as usize).ok_or("a level is missing")?;
        assert_eq!(read.len(), level.len(), "mip {mip} size");
        assert!(read == level, "mip {mip} differs after upload");
    }
    let mut truncated = bytes.clone();
    truncated.truncate(bytes.len() - 100);
    assert!(
        decoder
            .decode("truncated.ktx2", &truncated, codec, geometry)
            .is_err()
    );
    gpu.check()?;
    Ok(())
}

#[test]
fn the_scene_bench_decodes_every_page_it_loads() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = AtlasScene::new(&mut headless.init())?;
    scene.command("ktx2", &BAKED)?;
    let target = headless.offscreen(UVec2::new(64, 36));
    let mut report = [0.0; 5];
    for _ in 0..200 {
        headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
        scene.query("ktx2", &mut report)?;
        if report[3] > 0.0 && report[2] >= report[3] {
            break;
        }
    }
    assert_eq!(report[1], 16.0, "every baked page loads: {report:?}");
    assert_eq!(report[2], 32.0, "two rounds over sixteen pages: {report:?}");
    headless.gpu().check()?;
    Ok(())
}
