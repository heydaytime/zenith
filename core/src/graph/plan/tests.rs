use glam::UVec2;

use super::*;
use crate::graph::io::{
    ColorLoad, DepthLoad, Dest, Mips, PassIo, TargetDesc, TargetId, TargetSize,
};

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const CLEAR: ColorLoad = ColorLoad::Clear(wgpu::Color::BLACK);

struct Fixture {
    targets: Vec<DeclaredTarget>,
    passes: Vec<(&'static str, PassIo)>,
    memoryless: bool,
}

impl Fixture {
    fn new() -> Self {
        Self {
            targets: Vec::new(),
            passes: Vec::new(),
            memoryless: false,
        }
    }

    fn target(&mut self, desc: TargetDesc, lifetime: Lifetime) -> TargetId {
        self.targets.push(DeclaredTarget { desc, lifetime });
        TargetId((self.targets.len() - 1) as u16)
    }

    fn transient(&mut self, label: &'static str) -> TargetId {
        self.target(
            TargetDesc::new(label, HDR, TargetSize::Render(1.0)),
            Lifetime::Transient,
        )
    }

    fn pass(&mut self, name: &'static str, declare: impl FnOnce(&mut PassIo)) {
        let mut io = PassIo::default();
        declare(&mut io);
        self.passes.push((name, io));
    }

    fn plan(&self) -> Result<Plan, GraphError> {
        let passes: Vec<DeclaredPass<'_>> = self
            .passes
            .iter()
            .map(|(name, io)| DeclaredPass { name, io })
            .collect();
        plan(
            &self.targets,
            &passes,
            Extents {
                render: UVec2::new(640, 360),
                output: UVec2::new(1280, 720),
            },
            Device {
                supports_samples: &|_, samples| samples <= 4,
                max_dimension: 4096,
                memoryless: self.memoryless,
            },
        )
    }
}

fn physical_of(plan: &Plan, id: TargetId) -> usize {
    match plan.targets[id.index()].physical {
        PhysicalRef::Single(index) => index,
        PhysicalRef::Pair { .. } => usize::MAX,
    }
}

#[test]
fn disjoint_lifetimes_alias_and_overlapping_ones_do_not() {
    let mut graph = Fixture::new();
    let a = graph.transient("a");
    let b = graph.transient("b");
    let c = graph.transient("c");
    graph.pass("write_a", |io| {
        io.color(a, CLEAR);
    });
    graph.pass("a_to_b", |io| {
        io.color(b, CLEAR).sample(a);
    });
    graph.pass("b_to_c", |io| {
        io.color(c, CLEAR).sample(b);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(c);
    });
    let plan = graph.plan().unwrap();
    assert_eq!(plan.physical.len(), 2);
    assert_eq!(physical_of(&plan, a), physical_of(&plan, c));
    assert_ne!(physical_of(&plan, a), physical_of(&plan, b));
}

#[test]
fn different_descriptors_never_alias() {
    let mut graph = Fixture::new();
    let a = graph.transient("a");
    let half = graph.target(
        TargetDesc::new("half", HDR, TargetSize::Render(0.5)),
        Lifetime::Transient,
    );
    graph.pass("write_a", |io| {
        io.color(a, CLEAR);
    });
    graph.pass("a_to_half", |io| {
        io.color(half, CLEAR).sample(a);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(half);
    });
    let plan = graph.plan().unwrap();
    assert_eq!(plan.physical.len(), 2);
    assert_eq!(plan.targets[half.index()].extent, UVec2::new(320, 180));
}

#[test]
fn read_before_write_names_pass_and_target() {
    let mut graph = Fixture::new();
    let scene = graph.transient("scene");
    graph.pass("tonemap", |io| {
        io.output(CLEAR).sample(scene);
    });
    graph.pass("draw", |io| {
        io.color(scene, CLEAR);
    });
    let error = graph.plan().unwrap_err();
    assert!(matches!(
        error,
        GraphError::ReadBeforeWrite {
            pass: "tonemap",
            target: "scene",
            mip: 0
        }
    ));
    assert_eq!(
        error.to_string(),
        "pass `tonemap` reads mip 0 of `scene` before any earlier pass writes it"
    );
}

#[test]
fn loading_a_fresh_transient_is_a_read_before_write() {
    let mut graph = Fixture::new();
    let scene = graph.transient("scene");
    graph.pass("overlay", |io| {
        io.color(scene, ColorLoad::Load);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(scene);
    });
    assert!(matches!(
        graph.plan(),
        Err(GraphError::ReadBeforeWrite {
            pass: "overlay",
            ..
        })
    ));
}

#[test]
fn msaa_is_discarded_after_resolve_and_depth_without_readers_is_discarded() {
    let mut graph = Fixture::new();
    let msaa = graph.target(
        TargetDesc::new("msaa", HDR, TargetSize::Render(1.0)).samples(4),
        Lifetime::Transient,
    );
    let depth = graph.target(
        TargetDesc::depth("depth", TargetSize::Render(1.0)).samples(4),
        Lifetime::Transient,
    );
    let resolved = graph.transient("resolved");
    graph.pass("scene", |io| {
        io.color_resolved(
            msaa,
            Dest::Target {
                id: resolved,
                mip: 0,
            },
            CLEAR,
        )
        .depth(depth, DepthLoad::Clear(0.0));
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(resolved);
    });
    let plan = graph.plan().unwrap();
    let scene = &plan.passes[0];
    assert!(!scene.colors[0].store);
    assert!(!scene.depth.unwrap().store);
    assert!(plan.passes[1].colors[0].store);
}

#[test]
fn depth_read_by_a_later_pass_is_stored() {
    let mut graph = Fixture::new();
    let color = graph.transient("color");
    let depth = graph.target(
        TargetDesc::depth("depth", TargetSize::Render(1.0)),
        Lifetime::Transient,
    );
    graph.pass("scene", |io| {
        io.color(color, CLEAR).depth(depth, DepthLoad::Clear(0.0));
    });
    graph.pass("overlay", |io| {
        io.color(color, ColorLoad::Load).depth_read_only(depth);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(color);
    });
    let plan = graph.plan().unwrap();
    assert!(plan.passes[0].depth.unwrap().store);
    assert!(plan.passes[0].colors[0].store);
}

#[test]
fn resolve_mismatches_are_rejected() {
    let mut graph = Fixture::new();
    let single = graph.transient("single");
    let other = graph.transient("other");
    graph.pass("bad", |io| {
        io.color_resolved(single, Dest::Target { id: other, mip: 0 }, CLEAR);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(other);
    });
    assert!(matches!(
        graph.plan(),
        Err(GraphError::BadResolve {
            pass: "bad",
            reason: "the source is not multisampled",
            ..
        })
    ));
}

#[test]
fn attachments_of_different_sizes_are_rejected() {
    let mut graph = Fixture::new();
    let full = graph.transient("full");
    let half = graph.target(
        TargetDesc::new("half", HDR, TargetSize::Render(0.5)),
        Lifetime::Transient,
    );
    graph.pass("mrt", |io| {
        io.color(full, CLEAR).color(half, CLEAR);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(full).sample(half);
    });
    assert!(matches!(
        graph.plan(),
        Err(GraphError::AttachmentMismatch {
            pass: "mrt",
            target: "half",
            ..
        })
    ));
}

#[test]
fn mip_chains_track_each_level() {
    let mut graph = Fixture::new();
    let scene = graph.transient("scene");
    let chain = graph.target(
        TargetDesc::new("chain", HDR, TargetSize::Render(0.5)).max_mips(4),
        Lifetime::Transient,
    );
    graph.pass("scene", |io| {
        io.color(scene, CLEAR);
    });
    graph.pass("down0", |io| {
        io.color_mip(chain, 0, CLEAR).sample(scene);
    });
    graph.pass("down1", |io| {
        io.color_mip(chain, 1, CLEAR).sample_mip(chain, 0);
    });
    graph.pass("present_mip2", |io| {
        io.output(CLEAR).sample_mip(chain, 2);
    });
    assert!(matches!(
        graph.plan(),
        Err(GraphError::ReadBeforeWrite {
            pass: "present_mip2",
            target: "chain",
            mip: 2
        })
    ));
}

#[test]
fn sampling_the_mip_being_rendered_is_a_feedback_loop() {
    let mut graph = Fixture::new();
    let chain = graph.target(
        TargetDesc::new("chain", HDR, TargetSize::Render(1.0)).max_mips(2),
        Lifetime::Transient,
    );
    graph.pass("seed", |io| {
        io.encoder_write(chain, Mips::All, wgpu::TextureUsages::COPY_DST);
    });
    graph.pass("loop", |io| {
        io.color_mip(chain, 1, ColorLoad::Load).sample(chain);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(chain);
    });
    assert!(matches!(
        graph.plan(),
        Err(GraphError::FeedbackLoop {
            pass: "loop",
            target: "chain"
        })
    ));
}

#[test]
fn history_targets_are_readable_without_a_write_and_never_alias() {
    let mut graph = Fixture::new();
    let desc = TargetDesc::new("history", HDR, TargetSize::Render(1.0));
    let current = graph.target(
        desc,
        Lifetime::History {
            pair: 0,
            previous: false,
        },
    );
    let previous = graph.target(
        desc,
        Lifetime::History {
            pair: 0,
            previous: true,
        },
    );
    let scratch = graph.transient("scratch");
    graph.pass("resolve", |io| {
        io.color(current, CLEAR).sample(previous);
    });
    graph.pass("scratch", |io| {
        io.color(scratch, CLEAR).sample(current);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(scratch);
    });
    let plan = graph.plan().unwrap();
    assert_eq!(plan.physical.len(), 3);
    let PhysicalRef::Pair {
        textures,
        previous: false,
    } = plan.targets[current.index()].physical
    else {
        panic!("current half is not a pair");
    };
    assert_eq!(
        plan.targets[previous.index()].physical,
        PhysicalRef::Pair {
            textures,
            previous: true
        }
    );
    assert!(plan.passes[0].colors[0].store);
    let usage = plan.physical[textures[0]].usage;
    assert!(
        usage.contains(
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
        )
    );
}

#[test]
fn structural_errors_are_reported() {
    let mut graph = Fixture::new();
    graph.pass("empty", |_| {});
    assert!(matches!(
        graph.plan(),
        Err(GraphError::NoWork { pass: "empty" })
    ));

    let mut graph = Fixture::new();
    let target = graph.transient("t");
    graph.pass("mixed", |io| {
        io.color(target, CLEAR).compute();
    });
    assert!(matches!(
        graph.plan(),
        Err(GraphError::KindConflict { pass: "mixed", .. })
    ));

    let mut graph = Fixture::new();
    let target = graph.transient("t");
    graph.pass("only", |io| {
        io.color(target, CLEAR);
    });
    assert!(matches!(graph.plan(), Err(GraphError::OutputNeverWritten)));

    let mut graph = Fixture::new();
    graph.transient("orphan");
    graph.pass("present", |io| {
        io.output(CLEAR);
    });
    assert!(matches!(
        graph.plan(),
        Err(GraphError::UnusedTarget { target: "orphan" })
    ));

    let mut graph = Fixture::new();
    let wide = graph.target(
        TargetDesc::new("wide", HDR, TargetSize::Render(1.0)).samples(8),
        Lifetime::Transient,
    );
    graph.pass("present", |io| {
        io.output(CLEAR).sample(wide);
    });
    assert!(matches!(
        graph.plan(),
        Err(GraphError::UnsupportedSamples { samples: 8, .. })
    ));

    let mut graph = Fixture::new();
    let storage = graph.transient("storage");
    graph.pass("raster_storage", |io| {
        io.output(CLEAR).storage_write(storage, 0);
    });
    assert!(matches!(
        graph.plan(),
        Err(GraphError::AccessKind {
            pass: "raster_storage",
            ..
        })
    ));
}

#[test]
fn compute_storage_writes_feed_later_samples() {
    let mut graph = Fixture::new();
    let field = graph.transient("field");
    graph.pass("simulate", |io| {
        io.compute().storage_write(field, 0);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(field);
    });
    let plan = graph.plan().unwrap();
    assert_eq!(plan.passes[0].kind, PassKind::Compute);
    assert!(
        plan.physical[0]
            .usage
            .contains(wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING)
    );
}

fn msaa_scene(graph: &mut Fixture) -> (TargetId, TargetId, TargetId) {
    let msaa = graph.target(
        TargetDesc::new("msaa", HDR, TargetSize::Render(1.0)).samples(4),
        Lifetime::Transient,
    );
    let depth = graph.target(
        TargetDesc::depth("depth", TargetSize::Render(1.0)).samples(4),
        Lifetime::Transient,
    );
    let resolved = graph.transient("resolved");
    graph.pass("scene", |io| {
        io.color_resolved(
            msaa,
            Dest::Target {
                id: resolved,
                mip: 0,
            },
            CLEAR,
        )
        .depth(depth, DepthLoad::Clear(0.0));
    });
    (msaa, depth, resolved)
}

fn is_memoryless(plan: &Plan, id: TargetId) -> bool {
    plan.physical[physical_of(plan, id)]
        .usage
        .contains(wgpu::TextureUsages::TRANSIENT_ATTACHMENT)
}

#[test]
fn single_pass_attachments_become_memoryless_only_when_the_device_benefits() {
    for memoryless in [false, true] {
        let mut graph = Fixture::new();
        graph.memoryless = memoryless;
        let (msaa, depth, resolved) = msaa_scene(&mut graph);
        graph.pass("present", |io| {
            io.output(CLEAR).sample(resolved);
        });
        let plan = graph.plan().unwrap();
        assert_eq!(is_memoryless(&plan, msaa), memoryless);
        assert_eq!(is_memoryless(&plan, depth), memoryless);
        assert!(!is_memoryless(&plan, resolved));
        if memoryless {
            assert_eq!(
                plan.physical[physical_of(&plan, msaa)].usage,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TRANSIENT_ATTACHMENT
            );
        }
    }
}

#[test]
fn attachments_read_later_keep_their_memory() {
    let mut graph = Fixture::new();
    graph.memoryless = true;
    let (msaa, depth, resolved) = msaa_scene(&mut graph);
    graph.pass("overlay", |io| {
        io.color_resolved(
            msaa,
            Dest::Target {
                id: resolved,
                mip: 0,
            },
            ColorLoad::Load,
        )
        .depth_read_only(depth);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(resolved);
    });
    let plan = graph.plan().unwrap();
    assert!(!is_memoryless(&plan, msaa));
    assert!(!is_memoryless(&plan, depth));
    assert!(plan.passes[0].colors[0].store);
    assert!(plan.passes[0].depth.unwrap().store);
}

#[test]
fn sampled_or_encoder_written_targets_keep_their_memory() {
    let mut graph = Fixture::new();
    graph.memoryless = true;
    let depth = graph.target(
        TargetDesc::depth("depth", TargetSize::Render(1.0)),
        Lifetime::Transient,
    );
    let splat = graph.transient("splat");
    let color = graph.transient("color");
    graph.pass("prepass", |io| {
        io.depth(depth, DepthLoad::Clear(0.0));
    });
    graph.pass("splat", |io| {
        io.encoder_write(
            splat,
            Mips::Level(0),
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
    });
    graph.pass("scene", |io| {
        io.color(color, CLEAR).sample(depth).sample(splat);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(color);
    });
    let plan = graph.plan().unwrap();
    assert!(!is_memoryless(&plan, depth));
    assert!(!is_memoryless(&plan, splat));
    assert!(!is_memoryless(&plan, color));
}

#[test]
fn targets_beyond_the_device_limit_are_rejected() {
    let mut graph = Fixture::new();
    let huge = graph.target(
        TargetDesc::new("huge", HDR, TargetSize::Output(4.0)),
        Lifetime::Transient,
    );
    graph.pass("draw", |io| {
        io.color(huge, CLEAR);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample(huge);
    });
    let error = graph.plan().unwrap_err();
    assert!(matches!(
        error,
        GraphError::TargetTooLarge {
            target: "huge",
            width: 5120,
            height: 2880,
            max: 4096
        }
    ));
}

#[test]
fn a_graph_without_passes_never_writes_the_output() {
    assert!(matches!(
        Fixture::new().plan(),
        Err(GraphError::OutputNeverWritten)
    ));
}

#[test]
fn a_mip_beyond_the_chain_is_rejected() {
    let mut graph = Fixture::new();
    let scene = graph.transient("scene");
    graph.pass("draw", |io| {
        io.color(scene, CLEAR);
    });
    graph.pass("present", |io| {
        io.output(CLEAR).sample_mip(scene, 1);
    });
    assert!(matches!(
        graph.plan(),
        Err(GraphError::MipOutOfRange {
            pass: "present",
            target: "scene",
            mip: 1,
            mips: 1
        })
    ));
}

#[test]
fn more_color_attachments_than_the_device_binds_are_rejected() {
    let mut graph = Fixture::new();
    let labels = ["c0", "c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8"];
    let targets: Vec<TargetId> = labels.iter().map(|label| graph.transient(label)).collect();
    graph.pass("gbuffer", |io| {
        for target in &targets {
            io.color(*target, CLEAR);
        }
    });
    assert!(matches!(
        graph.plan(),
        Err(GraphError::TooManyAttachments {
            pass: "gbuffer",
            count: 9,
            max: 8
        })
    ));
}
