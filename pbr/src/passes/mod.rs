mod clusters;
mod forward;
mod ibl;
mod prepass;
mod reflect;
mod shadow;

pub use clusters::ClusterPass;
pub use forward::ForwardPass;
pub use ibl::IblPass;
pub use prepass::PrepassPass;
pub use reflect::ReflectStage;
pub use shadow::ShadowPass;

use zenith_core::graph::{Graph, PassError, PassHandle, Raster, TargetDesc, TargetId, TargetSize};
use zenith_core::mesh::Vertex;
use zenith_core::pipeline::RenderPipeline;
use zenith_core::{Gpu, wgpu};
use zenith_post::{AoInputs, AoOutput, AoSettings, Getter, Gtao};

use crate::material::Variant;
use crate::scene::{PbrScene, PbrWorld};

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
    let forward = graph.add_pass(ForwardPass::new(
        gpu,
        scene,
        targets,
        ao.as_ref().map(|output| output.ao),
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

#[derive(Clone, Debug)]
pub(crate) struct MeshPipelineSpec<'a> {
    pub label: &'a str,
    pub layout: &'a wgpu::PipelineLayout,
    pub module: &'a wgpu::ShaderModule,
    pub vertex: &'a str,
    pub fragment: Option<&'a str>,
    pub targets: &'a [Option<wgpu::ColorTargetState>],
    pub depth: wgpu::DepthStencilState,
}

pub(crate) fn variant_pipelines(gpu: &Gpu, spec: &MeshPipelineSpec<'_>) -> [RenderPipeline; 4] {
    Variant::ALL.map(|variant| {
        let constants = variant.constants();
        let options = wgpu::PipelineCompilationOptions {
            constants: &constants,
            ..Default::default()
        };
        gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(spec.label),
            layout: Some(spec.layout),
            vertex: wgpu::VertexState {
                module: spec.module,
                entry_point: Some(spec.vertex),
                compilation_options: options.clone(),
                buffers: &Vertex::BUFFERS,
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: variant.cull(),
                ..Default::default()
            },
            depth_stencil: Some(spec.depth.clone()),
            multisample: wgpu::MultisampleState::default(),
            fragment: spec
                .fragment
                .filter(|_| variant.masked || !spec.targets.is_empty())
                .map(|entry_point| wgpu::FragmentState {
                    module: spec.module,
                    entry_point: Some(entry_point),
                    compilation_options: options.clone(),
                    targets: spec.targets,
                }),
            multiview_mask: None,
            cache: None,
        })
    })
}

pub(crate) fn draw_batches(
    raster: &mut Raster<'_>,
    scene: &PbrScene,
    view: usize,
    pipelines: &[RenderPipeline; 4],
    pass: &'static str,
) -> Result<(), PassError> {
    let geometry = &scene.geometry;
    raster.set_vertex_buffer(0, geometry.vertices.slice(..));
    raster.set_index_buffer(geometry.indices.slice(..), wgpu::IndexFormat::Uint32);
    let mut bound_variant = None;
    let mut bound_material = None;
    let base = view as u32 * geometry.max_instances;
    for &index in &geometry.draw_order {
        let batch = geometry.batches[index as usize];
        let count = geometry.counts[index as usize][view];
        if count == 0 {
            continue;
        }
        let slot = &scene.materials[batch.material.0 as usize];
        if bound_variant != Some(slot.variant) {
            raster.set_pipeline(pipelines[slot.variant.index()].get()?);
            bound_variant = Some(slot.variant);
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
