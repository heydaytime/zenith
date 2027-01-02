#[cfg(not(target_arch = "wasm32"))]
mod bounce;
mod clusters;
mod forward;
mod ibl;
mod prepass;
#[cfg(not(target_arch = "wasm32"))]
mod rays;
mod reflect;
mod shadow;
mod skin;

#[cfg(not(target_arch = "wasm32"))]
pub use bounce::BouncePass;
pub use clusters::ClusterPass;
pub use forward::ForwardPass;
pub use ibl::IblPass;
pub use prepass::PrepassPass;
#[cfg(not(target_arch = "wasm32"))]
pub use rays::RayPass;
pub use reflect::ReflectStage;
pub use shadow::ShadowPass;
pub use skin::SkinPass;

use zenith_core::graph::{Graph, PassError, PassHandle, Raster, TargetDesc, TargetId, TargetSize};
use zenith_core::mesh::Vertex;
use zenith_core::pipeline::{RenderPipeline, StillCompiling};
use zenith_core::{Gpu, shader, wgpu};
use zenith_post::{AoInputs, AoOutput, AoSettings, Getter, Gtao};

use crate::material::Variant;
use crate::scene::{CAMERA_VIEW, MaterialLook, MaterialSlot, PbrScene, PbrWorld};
use crate::shaders::{NO_PROGRAM, with_program};

pub const NORMALS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const VELOCITY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PbrTargets {
    pub color: TargetId,
    pub depth: TargetId,
    pub view_normals_roughness: TargetId,
    pub velocity: TargetId,
}

#[derive(Clone, Copy, Debug)]
pub struct PbrPasses {
    pub targets: PbrTargets,
    pub ibl: PassHandle<IblPass>,
    pub clusters: PassHandle<ClusterPass>,
    pub shadow: PassHandle<ShadowPass>,
    pub prepass: PassHandle<PrepassPass>,
    pub forward: PassHandle<ForwardPass>,
    pub output: TargetId,
}

pub fn add_passes<W: PbrWorld>(
    graph: &mut Graph<W>,
    gpu: &Gpu,
    scene: &PbrScene,
    occlusion: Option<Getter<W, AoSettings>>,
    reflections: bool,
) -> (PbrPasses, Option<AoOutput<W>>) {
    let depth = graph.transient(TargetDesc::depth("pbr.depth", TargetSize::Render(1.0)));
    let view_normals_roughness = graph.transient(TargetDesc::new(
        "pbr.view_normals_roughness",
        NORMALS_FORMAT,
        TargetSize::Render(1.0),
    ));
    let velocity = graph.transient(TargetDesc::new(
        "pbr.velocity",
        VELOCITY_FORMAT,
        TargetSize::Render(1.0),
    ));
    let color = graph.transient(TargetDesc::new(
        "pbr.color",
        gpu.hdr_format(),
        TargetSize::Render(1.0),
    ));
    let targets = PbrTargets {
        color,
        depth,
        view_normals_roughness,
        velocity,
    };
    let ibl = graph.add_pass(IblPass::new(gpu, scene));
    graph.add_pass(SkinPass::new(gpu, scene));
    #[cfg(not(target_arch = "wasm32"))]
    if scene.traced() {
        graph.add_pass(RayPass::default());
    }
    let clusters = graph.add_pass(ClusterPass::new(gpu, scene));
    let shadow = graph.add_pass(ShadowPass::new(gpu, scene));
    let prepass = graph.add_pass(PrepassPass::new(gpu, scene, targets));
    let ao = occlusion.map(|settings| {
        Gtao::add(
            graph,
            gpu,
            AoInputs {
                depth,
                normals: None,
            },
            settings,
        )
    });
    let bounce = if ao.is_none() {
        add_bounce(graph, gpu, scene, targets)
    } else {
        None
    };
    let forward = graph.add_pass(ForwardPass::new(
        gpu,
        scene,
        targets,
        ao.as_ref().map(|output| output.ao),
        bounce,
    ));
    let output = if reflections {
        let traced = graph.transient(TargetDesc::new(
            "pbr.reflect.trace",
            wgpu::TextureFormat::Rgba16Float,
            TargetSize::Render(0.5),
        ));
        let output = graph.transient(TargetDesc::new(
            "pbr.reflected",
            gpu.hdr_format(),
            TargetSize::Render(1.0),
        ));
        graph.add_pass(ReflectStage::trace(gpu, scene, targets, traced));
        graph.add_pass(ReflectStage::resolve(gpu, scene, targets, traced, output));
        output
    } else {
        color
    };
    let passes = PbrPasses {
        targets,
        ibl,
        clusters,
        shadow,
        prepass,
        forward,
        output,
    };
    (passes, ao)
}

#[cfg(not(target_arch = "wasm32"))]
fn add_bounce<W: PbrWorld>(
    graph: &mut Graph<W>,
    gpu: &Gpu,
    scene: &PbrScene,
    targets: PbrTargets,
) -> Option<TargetId> {
    let rays = scene.rays.as_ref()?;
    let mut target = |label| {
        graph.transient(TargetDesc::new(
            label,
            bounce::BOUNCE_FORMAT,
            TargetSize::Render(0.5),
        ))
    };
    let found = target("pbr.bounce");
    let settled = target("pbr.bounce.settled");
    let layout = &rays.layout;
    graph.add_pass(BouncePass::new(gpu, scene, layout, targets, None, found));
    graph.add_pass(BouncePass::new(
        gpu,
        scene,
        layout,
        targets,
        Some(found),
        settled,
    ));
    Some(settled)
}

#[cfg(target_arch = "wasm32")]
fn add_bounce<W>(_: &mut Graph<W>, _: &Gpu, _: &PbrScene, _: PbrTargets) -> Option<TargetId> {
    None
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Features {
    lamps: bool,
    glass: bool,
}

impl Features {
    pub(crate) fn of(scene: &PbrScene) -> Self {
        Self {
            lamps: !scene.lamps.is_empty(),
            glass: scene.materials.iter().any(MaterialSlot::is_glass),
        }
    }

    pub(crate) fn constants(self) -> [(&'static str, f64); 2] {
        [switch("LAMPS", self.lamps), switch("GLASS", self.glass)]
    }
}

pub(crate) fn switch(name: &'static str, on: bool) -> (&'static str, f64) {
    (name, f64::from(u8::from(on)))
}

#[derive(Clone, Debug)]
pub(crate) struct MeshPipelineSpec<'a> {
    pub label: &'a str,
    pub layout: &'a wgpu::PipelineLayout,
    pub vertex: &'a str,
    pub fragment: Option<&'a str>,
    pub targets: &'a [Option<wgpu::ColorTargetState>],
    pub depth: wgpu::DepthStencilState,
}

pub(crate) type ProgramPipelines = Vec<[RenderPipeline; 4]>;

pub(crate) fn program_modules(
    gpu: &Gpu,
    scene: &PbrScene,
    label: &str,
    parts: &[&str],
) -> Vec<wgpu::ShaderModule> {
    std::iter::once(NO_PROGRAM)
        .chain(scene.programs.iter().map(String::as_str))
        .map(|program| shader::module(gpu, label, &with_program(parts, program)))
        .collect()
}

pub(crate) fn program_pipelines(
    gpu: &Gpu,
    scene: &PbrScene,
    parts: &[&str],
    spec: &MeshPipelineSpec<'_>,
) -> ProgramPipelines {
    program_modules(gpu, scene, spec.label, parts)
        .iter()
        .map(|module| Variant::ALL.map(|variant| spec.pipeline(gpu, module, variant, &[])))
        .collect()
}

impl MeshPipelineSpec<'_> {
    pub(crate) fn pipeline(
        &self,
        gpu: &Gpu,
        module: &wgpu::ShaderModule,
        variant: Variant,
        constants: &[(&str, f64)],
    ) -> RenderPipeline {
        let constants = [&variant.constants(), constants].concat();
        let options = wgpu::PipelineCompilationOptions {
            constants: &constants,
            ..Default::default()
        };
        gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: Some(self.layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(self.vertex),
                compilation_options: options.clone(),
                buffers: &Vertex::BUFFERS,
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: variant.cull(),
                ..Default::default()
            },
            depth_stencil: Some(self.depth.clone()),
            multisample: wgpu::MultisampleState::default(),
            fragment: self
                .fragment
                .filter(|_| variant.masked || !self.targets.is_empty())
                .map(|entry_point| wgpu::FragmentState {
                    module,
                    entry_point: Some(entry_point),
                    compilation_options: options.clone(),
                    targets: self.targets,
                }),
            multiview_mask: None,
            cache: None,
        })
    }
}

pub(crate) fn plain<'a>(
    pipelines: &'a ProgramPipelines,
) -> impl Fn(MaterialLook) -> Result<&'a wgpu::RenderPipeline, StillCompiling> {
    |look| pipelines[look.program][look.variant.index()].get()
}

pub(crate) fn draw_batches<'a>(
    raster: &mut Raster<'_>,
    scene: &PbrScene,
    view: usize,
    pipeline: impl Fn(MaterialLook) -> Result<&'a wgpu::RenderPipeline, StillCompiling>,
    pass: &'static str,
) -> Result<(), PassError> {
    let geometry = &scene.geometry;
    raster.set_vertex_buffer(0, geometry.vertices.slice(..));
    raster.set_index_buffer(geometry.indices.slice(..), wgpu::IndexFormat::Uint32);
    let mut bound_look = None;
    let mut bound_material = None;
    let base = view as u32 * geometry.max_instances;
    for &index in &geometry.draw_order {
        let batch = geometry.batches[index as usize];
        let count = geometry.counts[index as usize][view];
        if count == 0 {
            continue;
        }
        let slot = &scene.materials[batch.material.0 as usize];
        if view != CAMERA_VIEW && slot.is_glass() {
            continue;
        }
        let look = slot.look();
        if bound_look != Some(look) {
            raster.set_pipeline(pipeline(look)?);
            bound_look = Some(look);
        }
        if bound_material != Some(batch.material) {
            let group = slot.group.as_ref().ok_or_else(|| PassError::Failed {
                pass,
                message: "a material has no bind group; call PbrScene::prepare before rendering"
                    .to_owned(),
            })?;
            raster.set_bind_group(2, group, &[]);
            bound_material = Some(batch.material);
        }
        let mesh = geometry.meshes[batch.mesh.0 as usize];
        let first = base + batch.first;
        raster.draw_indexed(
            mesh.first_index..mesh.first_index + mesh.index_count,
            mesh.base_vertex,
            first..first + count,
        );
    }
    Ok(())
}
