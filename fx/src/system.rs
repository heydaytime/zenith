use zenith_core::graph::Raster;
use zenith_core::pipeline::StillCompiling;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, wgpu};

use crate::FxError;
use crate::clock::StepClock;
use crate::forces::{ForceRecord, ForceSet, Impulse};
use crate::layout::{PageSpan, ParticleLayout};
use crate::pipelines::{Pipelines, ResolveLayouts};
use crate::uniforms::{
    Dynamics, Morph, PageUniform, SimUniform, SpriteSettings, SpriteUniform, blend_rate,
};

const DRAW_ARGS_BYTES: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleConfig<'a> {
    pub count: u32,
    pub seed: u32,
    pub step: f32,
    pub max_steps: u32,
    pub shapes: &'a str,
    pub target_format: wgpu::TextureFormat,
}

#[derive(Debug)]
pub struct Page {
    pub span: PageSpan,
    pub positions: TrackedBuffer,
    pub velocities: TrackedBuffer,
    _info: TrackedBuffer,
    _large: TrackedBuffer,
    draw: TrackedBuffer,
    simulate_group: wgpu::BindGroup,
    sprite_group: wgpu::BindGroup,
    splat_group: wgpu::BindGroup,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct FrameWork {
    steps: u32,
    seed: bool,
    time: f32,
    impulse: ForceRecord,
}

#[derive(Debug)]
pub struct ParticleSystem {
    pub forces: ForceSet,
    pub morph: Morph,
    pub dynamics: Dynamics,
    pub sprites: SpriteSettings,
    pub speed: f32,
    layout: ParticleLayout,
    seed: u32,
    pages: Vec<Page>,
    pipelines: Pipelines,
    simulate_uniform: TrackedBuffer,
    sprite_uniform: TrackedBuffer,
    simulate_group: wgpu::BindGroup,
    sprite_group: wgpu::BindGroup,
    clock: StepClock,
    time: f64,
    pending_seed: bool,
    pending_impulse: Option<Impulse>,
    frame: FrameWork,
}

fn uniform_group(
    gpu: &Gpu,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

impl ParticleSystem {
    pub fn new(gpu: &Gpu, config: &ParticleConfig<'_>) -> Result<Self, FxError> {
        let layout = ParticleLayout::plan(config.count, gpu.limits())?;
        Ok(Self::with_layout(gpu, config, layout))
    }

    pub(crate) fn with_layout(
        gpu: &Gpu,
        config: &ParticleConfig<'_>,
        layout: ParticleLayout,
    ) -> Self {
        let pipelines = Pipelines::new(gpu, config.shapes, config.target_format);
        let simulate_uniform = gpu.uniform_buffer::<SimUniform>("fx.simulate.params");
        let sprite_uniform = gpu.uniform_buffer::<SpriteUniform>("fx.sprite.params");
        let simulate_group = uniform_group(
            gpu,
            "fx.simulate.params",
            &pipelines.simulate_params,
            &simulate_uniform,
        );
        let sprite_group = uniform_group(
            gpu,
            "fx.sprite.params",
            &pipelines.sprite_params,
            &sprite_uniform,
        );
        let mut system = Self {
            forces: ForceSet::default(),
            morph: Morph::settled(0),
            dynamics: Dynamics::default(),
            sprites: SpriteSettings::default(),
            speed: 1.0,
            pages: Vec::new(),
            seed: config.seed,
            layout,
            pipelines,
            simulate_uniform,
            sprite_uniform,
            simulate_group,
            sprite_group,
            clock: StepClock::new(config.step, config.max_steps),
            time: 0.0,
            pending_seed: true,
            pending_impulse: None,
            frame: FrameWork::default(),
        };
        system.allocate(gpu);
        system
    }

    fn allocate(&mut self, gpu: &Gpu) {
        self.pages.clear();
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
        for span in self.layout.pages() {
            let bytes = span.array_bytes();
            let positions = gpu.buffer("fx.positions", bytes, storage, MemoryCategory::Buffers);
            let velocities = gpu.buffer("fx.velocities", bytes, storage, MemoryCategory::Buffers);
            let info = gpu.buffer_init(
                "fx.page",
                bytemuck::bytes_of(&PageUniform {
                    base: span.base,
                    count: span.count,
                    pad: [0; 2],
                }),
                wgpu::BufferUsages::UNIFORM,
                MemoryCategory::Buffers,
            );
            let large = gpu.buffer(
                "fx.large",
                u64::from(span.count) * 4,
                wgpu::BufferUsages::STORAGE,
                MemoryCategory::Buffers,
            );
            let draw = gpu.buffer(
                "fx.draw",
                DRAW_ARGS_BYTES,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
                MemoryCategory::Buffers,
            );
            let resources = [&positions, &velocities, &info, &large, &draw];
            let group = |layout: &wgpu::BindGroupLayout, label, bindings: usize| {
                let entries: Vec<wgpu::BindGroupEntry<'_>> = resources[..bindings]
                    .iter()
                    .zip(0..)
                    .map(|(buffer, binding)| wgpu::BindGroupEntry {
                        binding,
                        resource: buffer.as_entire_binding(),
                    })
                    .collect();
                gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(label),
                    layout,
                    entries: &entries,
                })
            };
            let simulate_group = group(&self.pipelines.simulate_page, "fx.simulate.page", 3);
            let sprite_group = group(&self.pipelines.sprite_page, "fx.sprite.page", 4);
            let splat_group = group(&self.pipelines.splat_page, "fx.splat.page", 5);
            self.pages.push(Page {
                span: *span,
                positions,
                velocities,
                _info: info,
                _large: large,
                draw,
                simulate_group,
                sprite_group,
                splat_group,
            });
        }
        self.pending_seed = true;
    }

    pub fn set_count(&mut self, gpu: &Gpu, count: u32) -> Result<(), FxError> {
        if count == self.layout.count() {
            return Ok(());
        }
        let layout = ParticleLayout::plan(count, gpu.limits())?;
        self.pages.clear();
        self.layout = layout;
        self.allocate(gpu);
        Ok(())
    }

    pub fn reseed(&mut self, seed: u32) {
        self.seed = seed;
        self.pending_seed = true;
    }

    pub fn restart(&mut self, seed: u32, time: f64) {
        self.seed = seed;
        self.time = time;
        self.clock.restart();
        self.pending_seed = true;
        self.pending_impulse = None;
    }

    pub fn kick(&mut self, impulse: Impulse) {
        self.pending_impulse = Some(impulse);
    }

    pub fn advance(&mut self, dt: f32) {
        let steps = if self.speed > 0.0 {
            self.clock.advance(dt)
        } else {
            0
        };
        let impulse = if steps > 0 {
            self.pending_impulse.take().map(|impulse| impulse.record())
        } else {
            None
        };
        self.frame = FrameWork {
            steps,
            seed: std::mem::take(&mut self.pending_seed),
            time: self.time as f32,
            impulse: impulse.unwrap_or_default(),
        };
        self.time += f64::from(steps) * f64::from(self.step_dt());
    }

    fn step_dt(&self) -> f32 {
        self.clock.step() * if self.speed > 0.0 { self.speed } else { 1.0 }
    }

    pub fn count(&self) -> u32 {
        self.layout.count()
    }

    pub fn seed(&self) -> u32 {
        self.seed
    }

    pub fn time(&self) -> f64 {
        self.time
    }

    pub fn steps_taken(&self) -> u64 {
        self.clock.taken()
    }

    pub fn layout(&self) -> &ParticleLayout {
        &self.layout
    }

    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    pub fn gpu_bytes(&self) -> u64 {
        self.layout.gpu_bytes()
    }

    fn simulation_uniform(&self) -> SimUniform {
        let dt = self.step_dt();
        SimUniform {
            counts: [
                self.layout.count(),
                self.seed,
                self.frame.steps,
                self.forces.len() as u32,
            ],
            timing: [dt, self.frame.time, self.morph.progress, self.morph.stagger],
            shapes: [self.morph.from, self.morph.to, 0, 0],
            path: [self.morph.swirl, self.morph.lift, self.morph.wave, 0.0],
            rates: [
                self.dynamics.max_speed,
                blend_rate(self.dynamics.heat_rate, dt),
                blend_rate(self.dynamics.size_rate, dt),
                0.0,
            ],
            impulse: self.frame.impulse,
            forces: *self.forces.records(),
        }
    }

    pub(crate) fn resolve_layouts(&self) -> &ResolveLayouts {
        &self.pipelines.resolve_layouts
    }

    pub(crate) fn record_simulation(
        &self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::ComputePass<'_>,
    ) -> Result<(), StillCompiling> {
        if !self.frame.seed && self.frame.steps == 0 {
            return Ok(());
        }
        queue.write_buffer(
            &self.simulate_uniform,
            0,
            bytemuck::bytes_of(&self.simulation_uniform()),
        );
        pass.set_bind_group(1, &self.simulate_group, &[]);
        for (pipeline, run) in [
            (&self.pipelines.seed, self.frame.seed),
            (&self.pipelines.simulate, self.frame.steps > 0),
        ] {
            if !run {
                continue;
            }
            pass.set_pipeline(pipeline.get()?);
            for page in &self.pages {
                pass.set_bind_group(2, &page.simulate_group, &[]);
                pass.dispatch_workgroups(page.span.workgroups(), 1, 1);
            }
        }
        Ok(())
    }

    pub(crate) fn record_splat(
        &self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::ComputePass<'_>,
        accumulation: &wgpu::BindGroup,
    ) -> Result<(), StillCompiling> {
        queue.write_buffer(
            &self.sprite_uniform,
            0,
            bytemuck::bytes_of(&self.sprites.uniform()),
        );
        pass.set_bind_group(1, &self.sprite_group, &[]);
        pass.set_bind_group(3, accumulation, &[]);
        for page in &self.pages {
            pass.set_bind_group(2, &page.splat_group, &[]);
            pass.set_pipeline(self.pipelines.reset_draw.get()?);
            pass.dispatch_workgroups(1, 1, 1);
            pass.set_pipeline(self.pipelines.splat.get()?);
            pass.dispatch_workgroups(page.span.workgroups(), 1, 1);
        }
        Ok(())
    }

    pub(crate) fn record_resolve(
        &self,
        raster: &mut Raster<'_>,
        group: &wgpu::BindGroup,
        trails: bool,
        level: u32,
    ) -> Result<(), StillCompiling> {
        let pipeline = if trails {
            &self.pipelines.resolve_trail
        } else {
            &self.pipelines.resolve
        };
        raster.set_pipeline(pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.draw(0..3, level..level + 1);
        Ok(())
    }

    pub(crate) fn record_sprites(&self, raster: &mut Raster<'_>) -> Result<(), StillCompiling> {
        raster.set_pipeline(self.pipelines.sprites.get()?);
        raster.set_bind_group(1, &self.sprite_group, &[]);
        for page in &self.pages {
            raster.set_bind_group(2, &page.sprite_group, &[]);
            raster.draw_indirect(&page.draw, 0);
        }
        Ok(())
    }
}
