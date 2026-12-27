#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;

use zenith_core::assets::{
    AssetError, ImageMime, ImageSource, LayerRequest, LayerState, LoadState, TextureHandle,
    TextureOptions,
};
use zenith_core::texture::memory::MemoryCategory;
use zenith_core::{Gpu, wgpu};
use zenith_headless::{Headless, decode_image};

const WIDTH: u32 = 5;
const HEIGHT: u32 = 3;
const PROBE_WEBP: &[u8] = include_bytes!("../../atlas/src/probe.webp");

fn probe_pixels() -> Vec<u8> {
    (0..WIDTH * HEIGHT)
        .flat_map(|index| {
            let value = index * 17;
            [
                (value % 256) as u8,
                (255 - value % 256) as u8,
                (value * 7 % 256) as u8,
                [0, 1, 127, 128, 254, 255][index as usize % 6],
            ]
        })
        .collect()
}

fn probe_png() -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, WIDTH, HEIGHT);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_source_gamma(png::ScaledFloat::new(1.0));
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&probe_pixels())?;
    writer.finish()?;
    Ok(bytes)
}

#[test]
fn webp_preserves_straight_alpha_and_hidden_color() -> Result<(), Box<dyn Error>> {
    let image = decode_image(PROBE_WEBP, ImageMime::Webp)?;
    assert_eq!((image.width, image.height), (WIDTH, HEIGHT));
    assert_eq!(image.pixels, probe_pixels());
    Ok(())
}

#[test]
fn webp_expands_opaque_pixels_to_rgba() -> Result<(), Box<dyn Error>> {
    let bytes = webpx::Encoder::new_rgb(&[10, 20, 30, 40, 50, 60], 1, 2)
        .lossless(true)
        .encode(webpx::Unstoppable)?;
    let image = decode_image(&bytes, ImageMime::Webp)?;
    assert_eq!((image.width, image.height), (1, 2));
    assert_eq!(image.pixels, [10, 20, 30, 255, 40, 50, 60, 255]);
    Ok(())
}

#[test]
fn webp_rejects_a_truncated_image() {
    assert!(decode_image(&PROBE_WEBP[..PROBE_WEBP.len() / 2], ImageMime::Webp).is_err());
}

fn read_layer(
    gpu: &Gpu,
    texture: &wgpu::Texture,
    layer: u32,
    origin: [u32; 2],
) -> Result<Vec<u8>, Box<dyn Error>> {
    let row = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test.readback"),
        size: u64::from(row * HEIGHT),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: origin[0],
                y: origin[1],
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(HEIGHT),
            },
        },
        wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit(std::iter::once(encoder.finish()));
    buffer.map_async(wgpu::MapMode::Read, .., |_| {});
    gpu.wait_idle()?;
    let mapped = buffer.get_mapped_range(..)?;
    Ok(mapped
        .chunks(row as usize)
        .flat_map(|line| line[..(WIDTH * 4) as usize].iter().copied())
        .collect())
}

const PROBE_SHADER: &str = "
@group(0) @binding(0) var source: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return textureLoad(source, vec2i(position.xy), 0);
}
";

fn render_through_probe(
    gpu: &Gpu,
    view: &wgpu::TextureView,
    format: wgpu::TextureFormat,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test.probe"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let module = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("test.probe"),
            source: wgpu::ShaderSource::Wgsl(PROBE_SHADER.into()),
        });
    let pipeline = gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("test.probe"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("test.probe"),
        layout: &pipeline.get()?.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(view),
        }],
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("test.probe"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline.get()?);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
    gpu.queue.submit(std::iter::once(encoder.finish()));
    read_layer(gpu, &target, 0, [0, 0])
}

#[test]
fn encoded_bytes_arrive_unmodified_in_data_and_colour_textures() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let expected = probe_pixels();
    for (label, bytes, mime) in [
        ("probe.png", probe_png()?, "image/png"),
        ("probe.webp", PROBE_WEBP.to_vec(), "image/webp"),
    ] {
        for options in [
            TextureOptions {
                mips: false,
                ..TextureOptions::DATA
            },
            TextureOptions::DATA,
            TextureOptions::COLOR,
        ] {
            let handle = headless
                .assets()
                .load_texture_bytes(label, bytes.clone(), mime, options);
            assert_eq!(headless.assets().texture_state(handle), LoadState::Pending);
            let gpu = headless.gpu().clone();
            headless.assets().block_until_ready(&gpu)?;
            assert_eq!(headless.assets().texture_state(handle), LoadState::Ready);
            let view = headless.assets().texture(handle).clone();
            assert_eq!(view.texture().format(), options.format());
            let pixels = render_through_probe(&gpu, &view, options.format())?;
            assert_eq!(pixels, expected, "{label} {options:?}");
        }
    }
    headless.gpu().check()?;
    Ok(())
}

#[test]
fn images_load_into_a_layer_of_a_caller_array_at_an_origin() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let gpu = headless.gpu().clone();
    let array = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test.array"),
        size: wgpu::Extent3d {
            width: 16,
            height: 8,
            depth_or_array_layers: 3,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let assets = headless.assets();
    let loaded = assets.load_layer(LayerRequest {
        source: ImageSource::Bytes {
            label: "probe.webp".to_owned(),
            bytes: PROBE_WEBP.to_vec(),
            mime: ImageMime::Webp,
        },
        texture: &array,
        layer: 2,
        origin: [3, 4],
        priority: 0,
    });
    let overflowing = assets.load_layer(LayerRequest {
        source: ImageSource::Bytes {
            label: "late.png".to_owned(),
            bytes: probe_png()?,
            mime: ImageMime::Png,
        },
        texture: &array,
        layer: 0,
        origin: [12, 6],
        priority: 0,
    });
    let outside = assets.load_layer(LayerRequest {
        source: ImageSource::Path("missing.png".to_owned()),
        texture: &array,
        layer: 3,
        origin: [0, 0],
        priority: 0,
    });
    assert_eq!(assets.layer_state(outside), Some(LayerState::Failed));
    assert!(matches!(
        assets.layer_error(outside),
        Some(AssetError::Target { .. })
    ));
    assets.block_until_ready(&gpu)?;
    assert_eq!(assets.layer_state(loaded), Some(LayerState::Ready));
    assert_eq!(assets.layer_state(overflowing), Some(LayerState::Failed));
    assert_eq!(read_layer(&gpu, &array, 2, [3, 4])?, probe_pixels());
    assets.release_layer(loaded);
    assert_eq!(assets.layer_state(loaded), None);
    let stats = assets.image_stats();
    assert_eq!((stats.uploaded, stats.failed), (1, 2));
    gpu.check()?;
    Ok(())
}

#[test]
fn releasing_a_scope_frees_what_was_loaded_before_it() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let gpu = headless.gpu().clone();
    let options = TextureOptions::COLOR;
    let empty = gpu.memory().report().bytes(MemoryCategory::Textures);
    let loaded =
        headless
            .assets()
            .load_texture_bytes("probe.png", probe_png()?, "image/png", options);
    let in_flight = headless.assets().load_texture_bytes(
        "probe.webp",
        PROBE_WEBP.to_vec(),
        "image/webp",
        options,
    );
    headless.assets().block_until_ready(&gpu)?;
    let waiting =
        headless
            .assets()
            .load_texture_bytes("probe.png", probe_png()?, "image/png", options);
    let one = (gpu.memory().report().bytes(MemoryCategory::Textures) - empty) / 2;
    assert!(one > 0);

    let scope = headless.assets().begin_scope();
    let kept =
        headless
            .assets()
            .load_texture_bytes("probe.png", probe_png()?, "image/png", options);
    headless.assets().release_before(scope);

    for handle in [loaded, in_flight, waiting] {
        assert_eq!(headless.assets().texture_state(handle), LoadState::Failed);
        assert_eq!(
            headless.assets().error(handle.id()),
            Some(&AssetError::Released)
        );
        assert_eq!(headless.assets().path(handle.id()), None);
    }
    assert_eq!(headless.assets().pending(), 1);
    headless.assets().block_until_ready(&gpu)?;
    assert_eq!(headless.assets().texture_state(kept), LoadState::Ready);
    assert_eq!(headless.assets().pending(), 0);
    assert_eq!(
        gpu.memory().report().bytes(MemoryCategory::Textures) - empty,
        one
    );
    headless.gpu().check()?;
    Ok(())
}

#[test]
fn released_slots_are_reused_and_stale_handles_fail_loudly() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let gpu = headless.gpu().clone();
    let empty = gpu.memory().report().bytes(MemoryCategory::Textures);
    let png = probe_png()?;
    let assets = headless.assets();
    let first = assets.load_texture_bytes(
        "print-0.png",
        png.clone(),
        "image/png",
        TextureOptions::COLOR,
    );
    assets.block_until_ready(&gpu)?;
    let one = gpu.memory().report().bytes(MemoryCategory::Textures) - empty;
    let mut shown = first;
    for index in 1..4000 {
        let label = format!("print-{index}.png");
        let next =
            assets.load_texture_bytes(&label, png.clone(), "image/png", TextureOptions::COLOR);
        if index % 3 == 0 {
            assets.block_until_ready(&gpu)?;
            assert_eq!(assets.texture_state(next), LoadState::Ready);
            assert_eq!(assets.path(next.id()), Some(label.as_str()));
        }
        assets.release_texture(shown);
        assert_eq!(assets.texture_state(shown), LoadState::Failed);
        assert_eq!(assets.error(shown.id()), Some(&AssetError::Released));
        shown = next;
    }
    assets.block_until_ready(&gpu)?;
    assert_eq!(assets.slot_count(), 2);
    assert_eq!(assets.pending(), 0);
    assert_eq!(assets.texture_state(shown), LoadState::Ready);
    assert_eq!(assets.texture_state(first), LoadState::Failed);
    assert_eq!(assets.error(first.id()), Some(&AssetError::Released));
    assert_ne!(
        assets.texture(first).texture(),
        assets.texture(shown).texture()
    );
    assets.release_texture(first);
    assert_eq!(assets.texture_state(shown), LoadState::Ready);
    assert_eq!(
        gpu.memory().report().bytes(MemoryCategory::Textures) - empty,
        one
    );
    gpu.check()?;
    Ok(())
}

#[test]
fn a_completion_for_a_released_slot_never_lands_in_its_successor() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let gpu = headless.gpu().clone();
    let assets = headless.assets();
    let missing = assets.load_texture("cache/never-baked.png", TextureOptions::COLOR);
    assets.release_texture(missing);
    let decoding = assets.load_texture_bytes(
        "probe.webp",
        PROBE_WEBP.to_vec(),
        "image/webp",
        TextureOptions::COLOR,
    );
    assets.release_texture(decoding);
    let successor = assets.load_texture_bytes(
        "probe.png",
        probe_png()?,
        "image/png",
        TextureOptions::COLOR,
    );
    assert_eq!(assets.slot_count(), 1);
    assert_eq!(assets.pending(), 1);
    assets.block_until_ready(&gpu)?;
    assert_eq!(assets.texture_state(successor), LoadState::Ready);
    assert_eq!(assets.texture_state(missing), LoadState::Failed);
    assert_eq!(assets.error(missing.id()), Some(&AssetError::Released));
    assert_eq!(assets.image_stats().uploaded, 1);
    assert_eq!(assets.image_stats().cancelled, 1);
    assert_eq!(assets.pending(), 0);
    let again = assets.load_texture("cache/never-baked.png", TextureOptions::COLOR);
    assert_ne!(again, missing);
    assert!(matches!(
        assets.block_until_ready(&gpu),
        Err(AssetError::Io { .. })
    ));
    gpu.check()?;
    Ok(())
}

#[test]
fn repeated_scene_switches_keep_one_scene_of_slots_and_memory() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let gpu = headless.gpu().clone();
    let empty = gpu.memory().report().bytes(MemoryCategory::Textures);
    let png = probe_png()?;
    let assets = headless.assets();
    let mut previous = Vec::new();
    for round in 0..500 {
        let scope = assets.begin_scope();
        let loaded = [
            assets.load_texture_bytes("a.png", png.clone(), "image/png", TextureOptions::COLOR),
            assets.load_texture_bytes("b.png", png.clone(), "image/png", TextureOptions::DATA),
        ];
        if round % 2 == 0 {
            assets.block_until_ready(&gpu)?;
        }
        assets.release_before(scope);
        for handle in previous.drain(..) {
            assert_eq!(
                assets.error(TextureHandle::id(handle)),
                Some(&AssetError::Released)
            );
        }
        previous.extend(loaded);
    }
    assets.block_until_ready(&gpu)?;
    assert_eq!(assets.slot_count(), 4);
    assert_eq!(assets.pending(), 0);
    for handle in &previous {
        assert_eq!(assets.texture_state(*handle), LoadState::Ready);
    }
    let one_scene = gpu.memory().report().bytes(MemoryCategory::Textures) - empty;
    let scope = assets.begin_scope();
    assets.release_before(scope);
    assert_eq!(gpu.memory().report().bytes(MemoryCategory::Textures), empty);
    assert!(one_scene > 0);
    gpu.check()?;
    Ok(())
}

#[test]
fn an_unknown_mime_fails_the_texture_loudly() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let gpu = headless.gpu().clone();
    let assets = headless.assets();
    let handle = assets.load_texture_bytes("x.gif", vec![1, 2], "image/gif", TextureOptions::COLOR);
    assert!(matches!(
        assets.block_until_ready(&gpu),
        Err(AssetError::UnsupportedMime { .. })
    ));
    assert_eq!(assets.texture_state(handle), LoadState::Failed);
    Ok(())
}

#[test]
fn a_missing_cached_asset_names_the_bootstrap_script() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let gpu = headless.gpu().clone();
    let assets = headless.assets();
    assets.load_bytes("cache/never-baked.bin");
    match assets.block_until_ready(&gpu) {
        Err(AssetError::Io { path, message }) => {
            assert_eq!(path, "cache/never-baked.bin");
            assert!(message.contains("bun tools/bootstrap.ts"), "{message}");
            Ok(())
        }
        other => Err(format!("expected an I/O error, got {other:?}").into()),
    }
}
