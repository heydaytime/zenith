mod error;
mod exec;
mod io;
mod plan;
mod targets;
mod timer;

pub use error::{GraphError, PassError};
pub use exec::{DrawCounters, EncoderRecorder, PassCx, Raster};
pub use io::{
    ColorLoad, DepthLoad, Dest, History, Mips, PassIo, PassKind, TargetDesc, TargetId, TargetSize,
};
pub use targets::{ByParity, ParityTargets, Targets};

use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::UVec2;

use crate::Gpu;
use crate::camera::CameraUniform;
use crate::frame::{FrameTime, MAX_TIMED_PASSES};
use crate::globals::{FrameGlobals, GLOBALS_GROUP};
use plan::{DeclaredPass, DeclaredTarget, Extents, Lifetime, Plan, PlannedPass};
use timer::GpuTimer;

pub const MAX_COLOR_ATTACHMENTS: usize = 8;

pub trait Pass<W>: Any {
    fn name(&self) -> &'static str;

    fn declare(&self, io: &mut PassIo);

    fn resize(&mut self, _cx: &ResizeCx<'_>) -> Result<(), PassError> {
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError>;
}

#[derive(Debug)]
pub struct ResizeCx<'a> {
    pub gpu: &'a Gpu,
    pub targets: &'a Targets,
    pass: &'static str,
}

impl ResizeCx<'_> {
    pub fn pass(&self) -> &'static str {
        self.pass
    }

    fn single(&self, id: TargetId) -> Result<(), PassError> {
        if self.targets.is_history(id) {
            return Err(PassError::HistoryView {
                pass: self.pass,
                target: self.targets.desc(id).label,
            });
        }
        Ok(())
    }

    pub fn view(&self, id: TargetId) -> Result<&wgpu::TextureView, PassError> {
        self.single(id)?;
        Ok(self.targets.view(id))
    }

    pub fn mip_view(&self, id: TargetId, mip: u32) -> Result<&wgpu::TextureView, PassError> {
        self.single(id)?;
        Ok(self.targets.mip_view(id, mip))
    }

    pub fn by_parity<T>(
        &self,
        make: impl FnMut(ParityTargets<'_>) -> Result<T, PassError>,
    ) -> Result<ByParity<T>, PassError> {
        ByParity::build(self.targets, make)
    }
}

pub struct PassHandle<P> {
    graph: u64,
    index: usize,
    marker: PhantomData<fn() -> P>,
}

impl<P> Clone for PassHandle<P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P> Copy for PassHandle<P> {}

impl<P> fmt::Debug for PassHandle<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PassHandle")
            .field("graph", &self.graph)
            .field("index", &self.index)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BuildKey {
    output: UVec2,
    render: UVec2,
}

impl BuildKey {
    fn new(output: &crate::scene::RenderTarget<'_>, render_scale: f32) -> Self {
        let extent = output.extent.max(UVec2::ONE);
        Self {
            output: extent,
            render: (extent.as_vec2() * render_scale)
                .round()
                .as_uvec2()
                .max(UVec2::ONE),
        }
    }
}

#[derive(Debug)]
struct Built {
    plan: Plan,
    targets: Targets,
    key: BuildKey,
}

static NEXT_GRAPH: AtomicU64 = AtomicU64::new(1);

pub struct Graph<W> {
    id: u64,
    output_format: wgpu::TextureFormat,
    declared: Vec<DeclaredTarget>,
    passes: Vec<Box<dyn Pass<W>>>,
    names: Vec<&'static str>,
    globals: FrameGlobals,
    timer: GpuTimer,
    built: Option<Built>,
    shape_changed: bool,
    names_published: bool,
    history_pairs: u16,
}

impl<W> fmt::Debug for Graph<W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Graph")
            .field("passes", &self.names)
            .field("targets", &self.declared.len())
            .finish_non_exhaustive()
    }
}

impl<W: 'static> Graph<W> {
    pub fn new(gpu: &Gpu, output_format: wgpu::TextureFormat) -> Self {
        Self {
            output_format,
            id: NEXT_GRAPH.fetch_add(1, Ordering::Relaxed),
            declared: Vec::new(),
            passes: Vec::new(),
            names: Vec::new(),
            globals: FrameGlobals::new(gpu),
            timer: GpuTimer::new(gpu),
            built: None,
            shape_changed: true,
            names_published: false,
            history_pairs: 0,
        }
    }

    pub fn output_format(&self) -> wgpu::TextureFormat {
        self.output_format
    }

    fn declare_target(&mut self, desc: TargetDesc, lifetime: Lifetime) -> TargetId {
        self.shape_changed = true;
        self.declared.push(DeclaredTarget { desc, lifetime });
        TargetId((self.declared.len() - 1) as u16)
    }

    pub fn transient(&mut self, desc: TargetDesc) -> TargetId {
        self.declare_target(desc, Lifetime::Transient)
    }

    pub fn history(&mut self, desc: TargetDesc) -> History {
        let pair = self.history_pairs;
        self.history_pairs += 1;
        History {
            current: self.declare_target(
                desc,
                Lifetime::History {
                    pair,
                    previous: false,
                },
            ),
            previous: self.declare_target(
                desc,
                Lifetime::History {
                    pair,
                    previous: true,
                },
            ),
        }
    }

    pub fn add_pass<P: Pass<W>>(&mut self, pass: P) -> PassHandle<P> {
        self.shape_changed = true;
        self.names.push(pass.name());
        self.passes.push(Box::new(pass));
        PassHandle {
            graph: self.id,
            index: self.passes.len() - 1,
            marker: PhantomData,
        }
    }

    pub fn pass_mut<P: Pass<W>>(&mut self, handle: PassHandle<P>) -> Result<&mut P, GraphError> {
        if handle.graph != self.id {
            return Err(GraphError::ForeignHandle);
        }
        let node: &mut dyn Pass<W> = self
            .passes
            .get_mut(handle.index)
            .ok_or(GraphError::ForeignHandle)?
            .as_mut();
        let node: &mut dyn Any = node;
        node.downcast_mut::<P>().ok_or(GraphError::ForeignHandle)
    }

    fn build(
        &mut self,
        gpu: &Gpu,
        key: BuildKey,
        previous: Option<Targets>,
    ) -> Result<Built, GraphError> {
        if self.passes.len() > MAX_TIMED_PASSES {
            return Err(GraphError::TooManyPasses {
                count: self.passes.len(),
                max: MAX_TIMED_PASSES,
            });
        }
        let ios: Vec<PassIo> = self
            .passes
            .iter()
            .map(|pass| {
                let mut io = PassIo::default();
                pass.declare(&mut io);
                io
            })
            .collect();
        let declared: Vec<DeclaredPass<'_>> = self
            .names
            .iter()
            .zip(&ios)
            .map(|(name, io)| DeclaredPass { name, io })
            .collect();
        let supports = |format: wgpu::TextureFormat, samples: u32| {
            gpu.format_features(format)
                .flags
                .sample_count_supported(samples)
        };
        let plan = plan::plan(
            &self.declared,
            &declared,
            Extents {
                render: key.render,
                output: key.output,
            },
            plan::Device {
                supports_samples: &supports,
                max_dimension: gpu.limits().max_texture_dimension_2d,
                memoryless: gpu.memoryless_attachments(),
            },
        )?;
        let targets = Targets::build(gpu, &plan, previous);
        for (pass, name) in self.passes.iter_mut().zip(&self.names) {
            let cx = ResizeCx {
                gpu,
                targets: &targets,
                pass: name,
            };
            targets.begin_audit();
            let resized = pass.resize(&cx);
            let lone = targets.end_audit();
            resized?;
            if let Some(id) = lone {
                return Err(PassError::HistoryView {
                    pass: name,
                    target: targets.desc(id).label,
                }
                .into());
            }
        }
        self.timer.reset(self.passes.len());
        self.shape_changed = false;
        self.names_published = false;
        Ok(Built { plan, targets, key })
    }

    pub fn release_targets(&mut self, gpu: &Gpu) -> Result<(), GraphError> {
        if self.built.take().is_none() {
            return Ok(());
        }
        let key = BuildKey {
            output: UVec2::ONE,
            render: UVec2::ONE,
        };
        self.built = Some(self.build(gpu, key, None)?);
        Ok(())
    }

    pub fn render(
        &mut self,
        cx: &mut crate::scene::RenderCx<'_>,
        world: &W,
        camera: impl FnOnce(UVec2) -> CameraUniform,
    ) -> Result<(), GraphError> {
        let gpu = cx.gpu;
        if cx.output.format != self.output_format {
            return Err(GraphError::OutputFormat {
                made: self.output_format,
                given: cx.output.format,
            });
        }
        let key = BuildKey::new(&cx.output, cx.render_scale);
        let built = match self.built.take() {
            Some(built) if !self.shape_changed && built.key == key => built,
            stale => self.build(gpu, key, stale.map(|built| built.targets))?,
        };
        let built = self.built.insert(built);
        gpu.check()?;
        self.globals.write(gpu, &camera(key.render));
        let stats = &mut *cx.stats;
        if !self.names_published {
            stats.set_pass_names(&self.names);
            self.names_published = true;
        }
        self.timer.collect(stats)?;
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("zenith.graph"),
            });
        self.timer.begin_frame(&mut encoder);
        let mut counters = DrawCounters::default();
        let frame = FrameRefs {
            gpu,
            targets: &built.targets,
            output: cx.output.view,
            time: cx.time,
            globals: self.globals.bind_group(),
        };
        for (index, (node, planned)) in self.passes.iter_mut().zip(&built.plan.passes).enumerate() {
            let name = self.names[index];
            let timing = self.timer.slot(index);
            let timed = frame.run(
                node.as_mut(),
                planned,
                name,
                timing,
                &mut encoder,
                &mut counters,
                world,
            )?;
            if timed {
                self.timer.mark_written(index);
            }
        }
        gpu.queue.submit(std::iter::once(encoder.finish()));
        self.timer.after_submit(&gpu.queue);
        stats.record_draws(counters.draws, counters.triangles);
        built.targets.advance();
        Ok(())
    }
}

struct FrameRefs<'a> {
    gpu: &'a Gpu,
    targets: &'a Targets,
    output: &'a wgpu::TextureView,
    time: FrameTime,
    globals: &'a wgpu::BindGroup,
}

impl FrameRefs<'_> {
    fn dest_view(&self, dest: Dest) -> &wgpu::TextureView {
        match dest {
            Dest::Target { id, mip } if self.targets.mip_count(id) > 1 => {
                self.targets.mip_view(id, mip)
            }
            Dest::Target { id, .. } => self.targets.view(id),
            Dest::Output => self.output,
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one call site threads the frame's borrows"
    )]
    fn run<W: 'static>(
        &self,
        node: &mut dyn Pass<W>,
        planned: &PlannedPass,
        name: &'static str,
        timing: Option<timer::TimingSlot<'_>>,
        encoder: &mut wgpu::CommandEncoder,
        counters: &mut DrawCounters,
        world: &W,
    ) -> Result<bool, GraphError> {
        let recorder = match planned.kind {
            PassKind::Raster => {
                let mut colors: [Option<wgpu::RenderPassColorAttachment<'_>>;
                    MAX_COLOR_ATTACHMENTS] = std::array::from_fn(|_| None);
                for (slot, color) in colors.iter_mut().zip(&planned.colors) {
                    *slot = Some(wgpu::RenderPassColorAttachment {
                        view: self.dest_view(color.dest),
                        depth_slice: None,
                        resolve_target: color.resolve.map(|resolve| self.dest_view(resolve)),
                        ops: wgpu::Operations {
                            load: match color.load {
                                ColorLoad::Clear(value) => wgpu::LoadOp::Clear(value),
                                ColorLoad::Load => wgpu::LoadOp::Load,
                            },
                            store: store_op(color.store),
                        },
                    });
                }
                let depth = planned
                    .depth
                    .map(|depth| wgpu::RenderPassDepthStencilAttachment {
                        view: self.targets.view(depth.id),
                        depth_ops: depth.write.then_some(wgpu::Operations {
                            load: match depth.load {
                                DepthLoad::Clear(value) => wgpu::LoadOp::Clear(value),
                                DepthLoad::Load => wgpu::LoadOp::Load,
                            },
                            store: store_op(depth.store),
                        }),
                        stencil_ops: None,
                    });
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(name),
                    color_attachments: &colors[..planned.colors.len()],
                    depth_stencil_attachment: depth,
                    timestamp_writes: timing.map(|slot| slot.render(true)),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_bind_group(GLOBALS_GROUP, self.globals, &[]);
                PassCx::render_recorder(pass, counters)
            }
            PassKind::Compute => {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some(name),
                    timestamp_writes: timing.map(|slot| slot.compute(true)),
                });
                pass.set_bind_group(GLOBALS_GROUP, self.globals, &[]);
                exec::Recorder::Compute(pass)
            }
            PassKind::Encoder => PassCx::encoder_recorder(encoder, timing, self.globals, counters),
        };
        let mut cx = PassCx::new(
            self.gpu,
            self.targets,
            self.output,
            self.time,
            name,
            recorder,
        );
        node.execute(&mut cx, world)?;
        Ok(cx.timed())
    }
}

fn store_op(store: bool) -> wgpu::StoreOp {
    if store {
        wgpu::StoreOp::Store
    } else {
        wgpu::StoreOp::Discard
    }
}
