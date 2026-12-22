use zenith_core::graph::{Graph, TargetDesc, TargetSize};
use zenith_core::{Gpu, ZenithError, wgpu};
use zenith_post::{
    AoInputs, DEFAULT_BLOOM_LEVELS, DepthResolve, Gtao, PostChain, PostStack, VELOCITY_FORMAT,
};

use crate::cinematic::{Geometry, LabLit, LabPrepass, LitTargets};
use crate::config::{Effect, Effects, LAB_TONEMAP};
use crate::{LabPass, LabWorld, SAMPLES};

pub(crate) fn default_graph(gpu: &Gpu, output_format: wgpu::TextureFormat) -> Graph<LabWorld> {
    let hdr = gpu.msaa_hdr_format();
    let mut graph = Graph::new(gpu, output_format);
    let msaa =
        graph.transient(TargetDesc::new("lab.msaa", hdr, TargetSize::Render(1.0)).samples(SAMPLES));
    let depth =
        graph.transient(TargetDesc::depth("lab.depth", TargetSize::Render(1.0)).samples(SAMPLES));
    let color = graph.transient(TargetDesc::new("lab.color", hdr, TargetSize::Render(1.0)));
    graph.add_pass(LabPass::new(gpu, color, msaa, depth));
    PostChain::add(&mut graph, gpu, color, LAB_TONEMAP);
    graph
}

pub(crate) fn cinematic_graph(
    gpu: &Gpu,
    output_format: wgpu::TextureFormat,
    effects: Effects,
) -> Result<Graph<LabWorld>, ZenithError> {
    let hdr = gpu.msaa_hdr_format();
    let samples = effects.samples();
    let render = TargetSize::Render(1.0);
    let mut graph = Graph::new(gpu, output_format);
    let geometry = Geometry::new(gpu, effects.has(Effect::Props));
    let depth = graph.transient(TargetDesc::depth("lab.depth", render).samples(samples));
    let wants_velocity = effects.has(Effect::Taa) || effects.has(Effect::MotionBlur);
    let velocity = (wants_velocity && samples == 1)
        .then(|| graph.transient(TargetDesc::new("lab.velocity", VELOCITY_FORMAT, render)));
    let color = graph.transient(TargetDesc::new("lab.color", hdr, render));
    let msaa = (samples > 1)
        .then(|| graph.transient(TargetDesc::new("lab.msaa", hdr, render).samples(samples)));
    graph.add_pass(LabPrepass::new(
        gpu,
        geometry.clone(),
        depth,
        velocity,
        samples,
    ));
    let needs_depth = [
        Effect::Taa,
        Effect::Dof,
        Effect::Ao,
        Effect::AoComposite,
        Effect::MotionBlur,
    ]
    .into_iter()
    .any(|effect| effects.has(effect));
    let scene_depth = match (needs_depth, samples > 1) {
        (false, _) => None,
        (true, false) => Some(depth),
        (true, true) => Some(DepthResolve::add(&mut graph, gpu, depth)),
    };
    let ao = match scene_depth {
        Some(depth) if effects.has(Effect::Ao) => {
            let inputs = AoInputs {
                depth,
                normals: None,
            };
            Some(Gtao::add(&mut graph, gpu, inputs, |world: &LabWorld| world.post.ao).ao)
        }
        _ => None,
    };
    graph.add_pass(LabLit::new(
        gpu,
        geometry,
        LitTargets {
            color,
            msaa,
            depth,
            ao,
        },
        samples,
    ));
    let mut stack =
        PostStack::new(color, |world: &LabWorld| world.post.finish).bloom(DEFAULT_BLOOM_LEVELS);
    if let Some(depth) = scene_depth {
        stack = stack.depth(depth);
    }
    if let Some(velocity) = velocity {
        stack = stack.velocity(velocity);
    }
    if effects.has(Effect::AoComposite) {
        stack = stack.ambient_occlusion(|world: &LabWorld| world.post.ao);
    }
    if effects.has(Effect::Taa) {
        stack = stack.taa(|world: &LabWorld| world.post.taa);
    }
    if effects.has(Effect::Dof) {
        stack = stack.dof(|world: &LabWorld| world.post.dof);
    }
    if effects.has(Effect::MotionBlur) {
        stack = stack.motion_blur(|world: &LabWorld| world.post.motion_blur);
    }
    if effects.has(Effect::Upscale) {
        stack = stack.sharpen(|world: &LabWorld| world.post.sharpen);
    }
    if effects.has(Effect::Exposure) {
        stack = stack.auto_exposure(|world: &LabWorld| world.post.exposure);
    }
    stack.add(&mut graph, gpu)?;
    Ok(graph)
}
