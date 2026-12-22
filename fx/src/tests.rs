use std::error::Error;

use zenith_core::glam::Vec3;
use zenith_core::globals::FrameGlobals;
use zenith_core::{Gpu, shader, wgpu};

use crate::forces::{Force, Impulse};
use crate::layout::ParticleLayout;
use crate::shaders;
use crate::system::{ParticleConfig, ParticleSystem};
use crate::uniforms::Morph;

const TEST_SHAPES: &str = "
fn fx_shape(shape: u32, index: u32, count: u32, seed: u32, time: f32) -> FxShapePoint {
    let key = pcg(index ^ pcg(seed));
    let u = hash_unit(key);
    let v = hash_unit(pcg(key + 1u));
    let angle = TAU * u + time * 0.5;
    let radius = select(1.0 + v, 2.0 + fx_simplex(vec3f(u, v, 0.0) * 3.0).w, shape == 1u);
    let lift = select(0.1 * v, 0.0, shape == 1u);
    return FxShapePoint(vec3f(cos(angle) * radius, lift, sin(angle) * radius), v, 1.0 + v);
}
";

const COUNT: u32 = 3_000;
const FRAMES: u32 = 40;

fn gpu() -> Result<Gpu, Box<dyn Error>> {
    Ok(pollster::block_on(Gpu::request(
        Gpu::native_instance(),
        None,
    ))?)
}

fn config() -> ParticleConfig<'static> {
    ParticleConfig {
        count: COUNT,
        seed: 11,
        step: 1.0 / 120.0,
        max_steps: 4,
        shapes: TEST_SHAPES,
        target_format: wgpu::TextureFormat::Rgba16Float,
    }
}

fn configure(system: &mut ParticleSystem, frame: u32) -> Result<(), Box<dyn Error>> {
    system.forces.clear();
    system.forces.push(Force::Shape {
        stiffness: 2.0,
        damping: 0.7,
    })?;
    system.forces.push(Force::CurlNoise {
        frequency: 0.8,
        strength: 1.5,
        octaves: 2,
        drift: Vec3::new(0.1, 0.0, 0.0),
    })?;
    system.forces.push(Force::Point {
        position: Vec3::new(0.5, 0.0, 0.0),
        strength: 0.4,
        softening: 0.2,
        range: 0.0,
    })?;
    system.forces.push(Force::Line {
        origin: Vec3::new(0.0, 0.0, 3.0),
        direction: Vec3::NEG_Z,
        strength: 2.0,
        softening: 0.3,
        range: 1.5,
    })?;
    system.forces.push(Force::Vortex {
        center: Vec3::ZERO,
        axis: Vec3::Y,
        strength: 0.8,
        core: 0.5,
    })?;
    system.forces.push(Force::Drag { coefficient: 0.1 })?;
    system.forces.push(Force::Shock {
        center: Vec3::ZERO,
        radius: frame as f32 * 0.1,
        thickness: 0.3,
        strength: 4.0,
        heat: 0.5,
    })?;
    system.morph = Morph {
        from: 0,
        to: 1,
        progress: (frame as f32 / FRAMES as f32).min(1.0),
        stagger: 0.5,
        swirl: 1.2,
        lift: 0.4,
        wave: 0.6,
    };
    if frame == 10 {
        system.kick(Impulse {
            center: Vec3::ZERO,
            speed: 2.0,
            heat: 0.5,
            range: 3.0,
            swirl: 1.0,
        });
    }
    Ok(())
}

fn simulate(gpu: &Gpu, layout: ParticleLayout, seed: u32) -> Result<Vec<u8>, Box<dyn Error>> {
    let globals = FrameGlobals::new(gpu);
    let mut system = ParticleSystem::with_layout(gpu, &ParticleConfig { seed, ..config() }, layout);
    for frame in 0..FRAMES {
        configure(&mut system, frame)?;
        system.advance(if frame % 3 == 0 {
            1.0 / 30.0
        } else {
            1.0 / 60.0
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_bind_group(0, globals.bind_group(), &[]);
            system.record_simulation(&gpu.queue, &mut pass)?;
        }
        gpu.queue.submit(std::iter::once(encoder.finish()));
    }
    read_state(gpu, &system)
}

fn read_state(gpu: &Gpu, system: &ParticleSystem) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = Vec::new();
    for buffer in [true, false] {
        for page in system.pages() {
            let source = if buffer {
                &page.positions
            } else {
                &page.velocities
            };
            let size = page.span.array_bytes();
            let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx.test.readback"),
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            encoder.copy_buffer_to_buffer(source, 0, &staging, 0, size);
            gpu.queue.submit(std::iter::once(encoder.finish()));
            let (sender, receiver) = std::sync::mpsc::channel();
            staging.map_async(wgpu::MapMode::Read, .., move |result| {
                let _ignored = sender.send(result);
            });
            gpu.wait_idle()?;
            receiver.recv()??;
            bytes.extend_from_slice(&staging.get_mapped_range(..)?);
        }
    }
    gpu.check()?;
    Ok(bytes)
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect()
}

#[test]
fn simulation_shaders_compose_into_valid_wgsl() {
    shader::check_wgsl("fx.simulate", &shaders::simulation_parts(TEST_SHAPES)).unwrap();
    shader::check_wgsl("fx.sprites", &shaders::SPRITE_PARTS).unwrap();
    shader::check_wgsl("fx.splat", &shaders::SPLAT_PARTS).unwrap();
    shader::check_wgsl("fx.resolve", &shaders::RESOLVE_PARTS).unwrap();
    shader::check_wgsl("fx.resolve.trail", &shaders::RESOLVE_TRAIL_PARTS).unwrap();
}

#[test]
fn simulation_is_deterministic_and_independent_of_paging() -> Result<(), Box<dyn Error>> {
    let gpu = gpu()?;
    let single = ParticleLayout::plan(COUNT, &wgpu::Limits::default())?;
    let small = wgpu::Limits {
        max_storage_buffer_binding_size: 1024 * 16,
        ..wgpu::Limits::default()
    };
    let paged = ParticleLayout::plan(COUNT, &small)?;
    assert_eq!(single.pages().len(), 1);
    assert_eq!(paged.pages().len(), 3);
    let first = simulate(&gpu, single.clone(), 11)?;
    let second = simulate(&gpu, single.clone(), 11)?;
    let split = simulate(&gpu, paged, 11)?;
    assert_eq!(first, second);
    assert_eq!(first, split);
    let values = floats(&first);
    assert!(values.iter().all(|value| value.is_finite()));
    let moved = values
        .as_chunks::<4>()
        .0
        .iter()
        .take(COUNT as usize)
        .filter(|state| Vec3::new(state[0], state[1], state[2]).length() > 1.0e-3)
        .count();
    assert_eq!(moved, COUNT as usize);
    let other = simulate(&gpu, single, 12)?;
    assert_ne!(first, other);
    Ok(())
}
