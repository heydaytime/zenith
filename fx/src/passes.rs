use zenith_core::glam::UVec2;
use zenith_core::graph::{
    ColorLoad, Graph, History, Mips, Pass, PassCx, PassError, PassHandle, PassIo, ResizeCx,
    TargetId,
};
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, wgpu};

use crate::FxError;
use crate::pipelines::ResolveLayouts;
use crate::system::ParticleSystem;
use crate::uniforms::{LevelBlend, MAX_SPLAT_LEVELS, SplatUniform};

pub type Select<W> = fn(&W) -> &ParticleSystem;

const ACCUMULATION_BYTES_PER_QUAD: u64 = 48;

#[derive(Debug)]
pub struct SimulatePass<W> {
    name: &'static str,
    select: Select<W>,
}

impl<W> SimulatePass<W> {
    pub fn new(name: &'static str, select: Select<W>) -> Self {
        Self { name, select }
    }
}

impl<W: 'static> Pass<W> for SimulatePass<W> {
    fn name(&self) -> &'static str {
        self.name
    }

    fn declare(&self, io: &mut PassIo) {
        io.compute();
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let system = (self.select)(world);
        let queue = &cx.gpu.queue;
        let pass = cx.compute()?;
        system.record_simulation(queue, pass)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParticleTarget {
    Clear(TargetId, wgpu::Color),
    Trails(History),
}

impl ParticleTarget {
    pub fn current(self) -> TargetId {
        match self {
            Self::Clear(target, _) => target,
            Self::Trails(history) => history.current,
        }
    }
}

#[derive(Debug)]
struct Layer {
    target: ParticleTarget,
    resolve: [wgpu::BindGroup; 2],
}

#[derive(Debug)]
struct SplatGroups {
    compute: wgpu::BindGroup,
    layers: Vec<Layer>,
    extents: [UVec2; MAX_SPLAT_LEVELS],
}

#[derive(Debug)]
pub struct SplatPass<W> {
    name: &'static str,
    select: Select<W>,
    targets: Vec<ParticleTarget>,
    layouts: ResolveLayouts,
    params: TrackedBuffer,
    accumulation: Option<TrackedBuffer>,
    groups: Option<SplatGroups>,
    pub trail_decay: f32,
    pub haze_smoothing: f32,
}

impl<W> SplatPass<W> {
    fn group(
        &self,
        gpu: &Gpu,
        layout: &wgpu::BindGroupLayout,
        accumulation: &wgpu::Buffer,
        previous: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        let storage = wgpu::BindGroupEntry {
            binding: 0,
            resource: accumulation.as_entire_binding(),
        };
        let params = wgpu::BindGroupEntry {
            binding: 1,
            resource: self.params.as_entire_binding(),
        };
        let label = Some(self.name);
        match previous {
            Some(view) => gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label,
                layout,
                entries: &[
                    storage,
                    params,
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                ],
            }),
            None => gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label,
                layout,
                entries: &[storage, params],
            }),
        }
    }

    fn layer(
        &self,
        cx: &ResizeCx<'_>,
        target: ParticleTarget,
        accumulation: &wgpu::Buffer,
    ) -> Layer {
        let resolve = match target {
            ParticleTarget::Clear(..) => {
                let group = self.group(cx.gpu, &self.layouts.resolve, accumulation, None);
                [group.clone(), group]
            }
            ParticleTarget::Trails(history) => {
                let layout = &self.layouts.resolve_trail;
                [
                    self.group(
                        cx.gpu,
                        layout,
                        accumulation,
                        Some(cx.targets.view(history.previous)),
                    ),
                    self.group(
                        cx.gpu,
                        layout,
                        accumulation,
                        Some(cx.targets.view(history.current)),
                    ),
                ]
            }
        };
        Layer { target, resolve }
    }
}

fn accumulation_bytes(extent: UVec2) -> u64 {
    let quads = (extent + UVec2::ONE) / 2;
    u64::from(quads.x) * u64::from(quads.y) * ACCUMULATION_BYTES_PER_QUAD
}

impl<W: 'static> Pass<W> for SplatPass<W> {
    fn name(&self) -> &'static str {
        self.name
    }

    fn declare(&self, io: &mut PassIo) {
        for target in &self.targets {
            io.encoder_write(
                target.current(),
                Mips::Level(0),
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            );
            if let ParticleTarget::Trails(history) = *target {
                io.sample(history.previous);
            }
        }
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let mut extents = [UVec2::ZERO; MAX_SPLAT_LEVELS];
        for (extent, target) in extents.iter_mut().zip(&self.targets) {
            *extent = cx.targets.extent(target.current());
        }
        let bytes: u64 = extents
            .iter()
            .map(|extent| accumulation_bytes(*extent))
            .sum();
        let limit = cx.gpu.limits().max_storage_buffer_binding_size;
        if bytes > limit {
            return Err(PassError::Failed {
                pass: self.name,
                message: format!(
                    "a {}x{} target needs a {bytes}-byte splat buffer; the device binds at most {limit}",
                    extents[0].x, extents[0].y
                ),
            });
        }
        self.groups = None;
        let accumulation = cx.gpu.buffer(
            "fx.accumulation",
            bytes,
            wgpu::BufferUsages::STORAGE,
            MemoryCategory::Buffers,
        );
        let compute = self.group(cx.gpu, &self.layouts.accumulation, &accumulation, None);
        let layers = self
            .targets
            .iter()
            .map(|target| self.layer(cx, *target, &accumulation))
            .collect();
        self.groups = Some(SplatGroups {
            compute,
            layers,
            extents,
        });
        self.accumulation = Some(accumulation);
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let system = (self.select)(world);
        let Some(groups) = &self.groups else {
            return Err(cx.fail("executed before resize built the splat buffer"));
        };
        let gpu = cx.gpu;
        let targets = cx.targets;
        let mut blending = [LevelBlend::new(0.0, 0.0); MAX_SPLAT_LEVELS];
        for ((blend, layer), level) in blending.iter_mut().zip(&groups.layers).zip(0..) {
            if let ParticleTarget::Trails(_) = layer.target {
                let smoothing = if level == 0 { 0.0 } else { self.haze_smoothing };
                *blend = LevelBlend::new(self.trail_decay, smoothing);
            }
        }
        let count = groups.layers.len();
        gpu.queue.write_buffer(
            &self.params,
            0,
            bytemuck::bytes_of(&SplatUniform::new(
                &groups.extents[..count],
                &blending[..count],
            )),
        );
        let parity = targets.history_parity();
        let encoder = cx.encoder()?;
        {
            let mut compute = encoder.compute_pass(self.name);
            system.record_splat(&gpu.queue, &mut compute, &groups.compute)?;
        }
        for (layer, level) in groups.layers.iter().zip(0..) {
            let (load, trails) = match layer.target {
                ParticleTarget::Clear(_, color) => (wgpu::LoadOp::Clear(color), false),
                ParticleTarget::Trails(_) => (wgpu::LoadOp::Clear(wgpu::Color::BLACK), true),
            };
            let mut raster = encoder.render_pass(
                self.name,
                &[Some(wgpu::RenderPassColorAttachment {
                    view: targets.view(layer.target.current()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                None,
            );
            system.record_resolve(&mut raster, &layer.resolve[parity], trails, level)?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct SpritePass<W> {
    name: &'static str,
    select: Select<W>,
    target: TargetId,
}

impl<W: 'static> Pass<W> for SpritePass<W> {
    fn name(&self) -> &'static str {
        self.name
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.target, ColorLoad::Load);
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let system = (self.select)(world);
        system.record_sprites(cx.raster()?)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassNames {
    pub splat: &'static str,
    pub sprites: &'static str,
}

#[derive(Debug)]
pub struct ParticlePasses<W> {
    pub splat: PassHandle<SplatPass<W>>,
    pub sprites: PassHandle<SpritePass<W>>,
    pub output: TargetId,
}

impl<W> Clone for ParticlePasses<W> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<W> Copy for ParticlePasses<W> {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleTargets<'a> {
    pub sharp: ParticleTarget,
    pub haze: &'a [ParticleTarget],
}

pub fn add_particle_passes<W: 'static>(
    graph: &mut Graph<W>,
    gpu: &Gpu,
    system: &ParticleSystem,
    select: Select<W>,
    targets: ParticleTargets<'_>,
    names: PassNames,
) -> Result<ParticlePasses<W>, FxError> {
    if targets.haze.len() >= MAX_SPLAT_LEVELS {
        return Err(FxError::HazeLevels {
            requested: targets.haze.len(),
            max: MAX_SPLAT_LEVELS - 1,
        });
    }
    let target = targets.sharp;
    let splat = graph.add_pass(SplatPass {
        name: names.splat,
        select,
        targets: std::iter::once(target)
            .chain(targets.haze.iter().copied())
            .collect(),
        layouts: system.resolve_layouts().clone(),
        params: gpu.uniform_buffer::<SplatUniform>("fx.splat.params"),
        accumulation: None,
        groups: None,
        trail_decay: 0.0,
        haze_smoothing: 0.0,
    });
    let sprites = graph.add_pass(SpritePass {
        name: names.sprites,
        select,
        target: target.current(),
    });
    Ok(ParticlePasses {
        splat,
        sprites,
        output: target.current(),
    })
}
