#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;

use zenith_core::assets::LoadState;
use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_core::texture::memory::MemoryCategory;
use zenith_core::texture::mip_extent;
use zenith_core::{Gpu, SlotProblem, ZenithError, wgpu};
use zenith_headless::Headless;
use zenith_magazine::MagazineScene;
use zenith_magazine::slots::Slots;

const REBINDS: usize = 200;
const SLOT: u32 = 16;

#[test]
fn rebinding_a_slot_frees_the_texture_it_replaced() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let textures = |headless: &Headless| {
        headless
            .gpu()
            .memory()
            .report()
            .bytes(MemoryCategory::Textures)
    };
    let empty = textures(&headless);
    let mut scene = support::printed(&mut headless, 0)?;
    let target = headless.offscreen(UVec2::new(320, 200));
    let gpu = headless.gpu().clone();
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    let settled = textures(&headless);
    assert!(settled > empty, "the bound textures should be on the GPU");
    for rebind in 0..REBINDS {
        let page = if rebind % 2 == 0 { "page1" } else { "cover" };
        scene.bind_texture(headless.assets(), 0, &support::fixture(page))?;
        headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    }
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    gpu.wait_idle()?;
    assert!(scene.ready());
    let after = textures(&headless);
    assert!(
        after <= settled,
        "texture memory grew from {settled} to {after} bytes over {REBINDS} rebinds"
    );
    Ok(())
}

#[test]
fn a_rebound_slot_shows_its_print_until_the_new_one_has_loaded() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let gpu = headless.gpu().clone();
    let mut slots = Slots::default();
    let (cover, page, spine) = (
        support::fixture("cover"),
        support::fixture("page1"),
        support::fixture("spine"),
    );

    slots.bind(headless.assets(), 0, &cover)?;
    assert_eq!(slots.shown(headless.assets(), Some(0)), None);
    headless.assets().block_until_ready(&gpu)?;
    let first = slots
        .shown(headless.assets(), Some(0))
        .ok_or("the cover loaded")?;

    slots.bind(headless.assets(), 0, &page)?;
    slots.settle(headless.assets());
    assert_eq!(slots.shown(headless.assets(), Some(0)), Some(first));
    slots.bind(headless.assets(), 0, &spine)?;
    slots.settle(headless.assets());
    assert_eq!(slots.shown(headless.assets(), Some(0)), Some(first));
    assert!(slots.loading(headless.assets()));

    headless.assets().block_until_ready(&gpu)?;
    let last = slots
        .shown(headless.assets(), Some(0))
        .ok_or("the spine loaded")?;
    assert_ne!(last, first);
    assert_eq!(headless.assets().texture_state(first), LoadState::Ready);
    slots.settle(headless.assets());
    assert_eq!(headless.assets().texture_state(first), LoadState::Failed);
    assert_eq!(slots.shown(headless.assets(), Some(0)), Some(last));

    slots.bind(headless.assets(), 0, &page)?;
    slots.unbind(headless.assets(), 0)?;
    assert_eq!(slots.shown(headless.assets(), Some(0)), None);
    assert_eq!(headless.assets().texture_state(last), LoadState::Failed);
    Ok(())
}

#[test]
fn a_slot_shared_with_another_keeps_its_texture() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = MagazineScene::new(&mut headless.init())?;
    support::command(&mut scene, &[("leaves", &[2.0])])?;
    let target = headless.offscreen(UVec2::new(320, 200));
    let cover = support::fixture("spine");
    scene.bind_texture(headless.assets(), 0, &cover)?;
    scene.bind_texture(headless.assets(), 3, &cover)?;
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    let shared = headless
        .gpu()
        .memory()
        .report()
        .bytes(MemoryCategory::Textures);
    scene.bind_texture(headless.assets(), 0, &support::fixture("page1"))?;
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    let after = headless
        .gpu()
        .memory()
        .report()
        .bytes(MemoryCategory::Textures);
    assert!(
        after > shared,
        "slot 3 still shows the cover, so it must stay loaded beside page 1"
    );
    Ok(())
}

#[test]
fn binding_an_unknown_slot_fails() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = MagazineScene::new(&mut headless.init())?;
    for slot in [5, 15, 144] {
        assert!(
            scene
                .bind_texture(headless.assets(), slot, &support::fixture("cover"))
                .is_err(),
            "slot {slot}"
        );
    }
    Ok(())
}

const INK: [u8; 4] = [200, 40, 90, 255];
const REPRINTS: usize = 50;

const COPY_MIP: &str = "
@group(0) @binding(0) var level: texture_2d<f32>;

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return textureLoad(level, vec2u(position.xy), 0);
}
";

fn read_mip(gpu: &Gpu, texture: &wgpu::Texture, mip: u32) -> Result<Vec<u8>, Box<dyn Error>> {
    let (width, height) = mip_extent(texture.width(), texture.height(), mip);
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let device = &gpu.device;
    let copy = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("reprint.copy"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: texture.format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("reprint.copy"),
        source: wgpu::ShaderSource::Wgsl(COPY_MIP.into()),
    });
    let pipeline = gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("reprint.copy"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vertex"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fragment"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(texture.format().into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let level = texture.create_view(&wgpu::TextureViewDescriptor {
        base_mip_level: mip,
        mip_level_count: Some(1),
        ..Default::default()
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("reprint.copy"),
        layout: &pipeline.get()?.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&level),
        }],
    });
    let padded_row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("reprint.readback"),
        size: u64::from(padded_row * height),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let target = copy.create_view(&wgpu::TextureViewDescriptor::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("reprint.copy"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline.get()?);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
    encoder.copy_texture_to_buffer(
        copy.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(height),
            },
        },
        size,
    );
    gpu.queue.submit(std::iter::once(encoder.finish()));
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |result| {
        let _ignored = sender.send(result);
    });
    gpu.wait_idle()?;
    receiver.recv()??;
    let mapped = buffer.get_mapped_range(..)?;
    Ok(mapped
        .chunks(padded_row as usize)
        .flat_map(|row| &row[..(width * 4) as usize])
        .copied()
        .collect())
}

fn ink(gpu: &Gpu, texture: &wgpu::Texture) {
    let pixels = INK.repeat((texture.width() * texture.height()) as usize);
    gpu.queue.write_texture(
        texture.as_image_copy(),
        &pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(texture.width() * 4),
            rows_per_image: Some(texture.height()),
        },
        wgpu::Extent3d {
            width: texture.width(),
            height: texture.height(),
            depth_or_array_layers: 1,
        },
    );
}

fn inked(pixels: &[u8]) -> bool {
    pixels.chunks(4).all(|pixel| {
        pixel
            .iter()
            .zip(INK)
            .all(|(got, want)| got.abs_diff(want) <= 1)
    })
}

#[test]
fn rewriting_a_print_regenerates_its_mips_in_place() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::printed(&mut headless, 2)?;
    let target = headless.offscreen(UVec2::new(320, 200));
    let page = support::fixture(support::PAGES[0]);
    let handle = scene.bound_texture(SLOT)?;
    let gpu = headless.gpu().clone();
    assert!(
        headless
            .assets()
            .rewrite_texture(&gpu, handle, |_| ())?
            .is_none()
    );
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    let texture = headless
        .assets()
        .rewrite_texture(&gpu, handle, wgpu::Texture::clone)?
        .ok_or("the bound print should be resident after a frame")?;
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    let last = texture.mip_level_count() - 1;
    let middle = last / 2;
    assert!(last > 1, "a print carries a mip chain");
    assert!(!inked(&read_mip(&gpu, &texture, last)?));
    let textures = |headless: &Headless| {
        headless
            .gpu()
            .memory()
            .report()
            .bytes(MemoryCategory::Textures)
    };
    let settled = textures(&headless);
    for _ in 0..REPRINTS {
        headless
            .assets()
            .rewrite_texture(&gpu, handle, |texture| ink(&gpu, texture))?;
        headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    }
    assert!(inked(&read_mip(&gpu, &texture, 0)?));
    assert!(inked(&read_mip(&gpu, &texture, middle)?));
    assert!(inked(&read_mip(&gpu, &texture, last)?));
    assert_eq!(textures(&headless), settled);
    assert_eq!(scene.bound_texture(SLOT)?, handle);

    scene.bind_texture(headless.assets(), SLOT, &page)?;
    let fresh = scene.bound_texture(SLOT)?;
    assert_ne!(
        fresh, handle,
        "the rewritten texture no longer stands for its path"
    );
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    let reloaded = headless
        .assets()
        .rewrite_texture(&gpu, fresh, wgpu::Texture::clone)?
        .ok_or("the rebound print should be resident after a frame")?;
    assert!(!inked(&read_mip(&gpu, &reloaded, last)?));
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    assert_eq!(textures(&headless), settled);
    Ok(())
}

#[test]
fn bound_texture_names_what_is_wrong_with_the_slot() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = support::printed(&mut headless, 1)?;
    scene.bind_texture(headless.assets(), 3, &support::fixture("cover"))?;
    for slot in [5, 15, 144] {
        assert!(
            matches!(
                scene.bound_texture(slot),
                Err(ZenithError::BadCommand { .. })
            ),
            "slot {slot}"
        );
    }
    assert!(matches!(
        scene.bound_texture(SLOT + 2),
        Err(ZenithError::Slot {
            slot: 18,
            problem: SlotProblem::Unbound
        })
    ));
    assert!(matches!(
        scene.bound_texture(0),
        Err(ZenithError::Slot {
            slot: 0,
            problem: SlotProblem::Shared(3)
        })
    ));
    let target = headless.offscreen(UVec2::new(320, 200));
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    scene.bind_texture(headless.assets(), 3, &support::fixture(support::PAGES[2]))?;
    assert!(matches!(
        scene.bound_texture(0),
        Err(ZenithError::Slot {
            problem: SlotProblem::Shared(3),
            ..
        })
    ));
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    headless.frame(&mut scene, &target, 1.0 / 60.0, 1.0)?;
    assert!(scene.bound_texture(0).is_ok());
    assert!(scene.bound_texture(SLOT).is_ok());
    Ok(())
}
