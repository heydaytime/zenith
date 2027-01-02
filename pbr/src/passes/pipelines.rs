use std::collections::HashMap;

use zenith_core::mesh::Vertex;
use zenith_core::pipeline::{RenderPipeline, StillCompiling};
use zenith_core::{Gpu, shader, wgpu};

use super::{Features, switch};
use crate::material::Variant;
use crate::scene::{Layer, MaterialLook, PbrScene};
use crate::shaders::{NO_PROGRAM, with_program};

#[derive(Debug)]
pub(crate) struct MeshPipelineSpec {
    pub label: &'static str,
    pub layout: wgpu::PipelineLayout,
    pub vertex: &'static str,
    pub fragment: &'static str,
    pub targets: Vec<Option<wgpu::ColorTargetState>>,
    pub depth: wgpu::DepthStencilState,
    pub lit: bool,
}

#[derive(Debug)]
pub(crate) struct MeshPipelines {
    spec: MeshPipelineSpec,
    modules: Vec<wgpu::ShaderModule>,
    made: HashMap<(MaterialLook, Features), RenderPipeline>,
}

impl MeshPipelines {
    pub(crate) fn new(gpu: &Gpu, scene: &PbrScene, parts: &[&str], spec: MeshPipelineSpec) -> Self {
        let modules = std::iter::once(NO_PROGRAM)
            .chain(scene.programs.iter().map(String::as_str))
            .map(|program| shader::module(gpu, spec.label, &with_program(parts, program)))
            .collect();
        let mut pipelines = Self {
            spec,
            modules,
            made: HashMap::new(),
        };
        if !scene.traced() {
            let looks = (0..pipelines.modules.len()).flat_map(|program| {
                Variant::COMMON.map(|variant| MaterialLook {
                    program,
                    coated: program > 0,
                    variant,
                    layer: Layer::Solid,
                })
            });
            pipelines.make(gpu, looks, Features::default());
        }
        pipelines
    }

    pub(crate) fn ready(&mut self, gpu: &Gpu, scene: &PbrScene, features: Features) {
        let lit = self.spec.lit;
        let looks = scene
            .looks()
            .filter(|look| lit || look.layer == Layer::Solid);
        let shine = looks.clone().filter(|look| look.layer == Layer::Tint);
        let shine = shine.map(|look| MaterialLook {
            layer: Layer::Shine,
            ..look
        });
        let looks = looks.chain(shine);
        self.make(gpu, looks, features);
    }

    fn key(&self, look: MaterialLook, features: Features) -> (MaterialLook, Features) {
        if self.spec.lit {
            return (look, features);
        }
        let coated = false;
        (MaterialLook { coated, ..look }, Features::default())
    }

    fn make(&mut self, gpu: &Gpu, looks: impl Iterator<Item = MaterialLook>, features: Features) {
        let mut wanted = Vec::new();
        for look in looks {
            let key = self.key(look, features);
            if !self.made.contains_key(&key) && !wanted.contains(&key) {
                wanted.push(key);
            }
        }
        if wanted.is_empty() {
            return;
        }
        let (spec, modules) = (&self.spec, &self.modules);
        let made = gpu.render_pipelines(&wanted, |(look, features), create| {
            spec.describe(&modules[look.program], *look, *features, create);
        });
        self.made.extend(wanted.into_iter().zip(made));
    }

    pub(crate) fn get(
        &self,
        look: MaterialLook,
        features: Features,
    ) -> Result<&wgpu::RenderPipeline, StillCompiling> {
        self.made[&self.key(look, features)]
            .get()
            .or_else(|waiting| {
                let simplest = MaterialLook {
                    coated: look.program > 0,
                    ..look
                };
                self.made
                    .get(&self.key(simplest, Features::default()))
                    .map_or(Err(waiting), RenderPipeline::get)
            })
    }
}

fn blending(layer: Layer) -> Option<wgpu::BlendState> {
    let (src_factor, dst_factor) = match layer {
        Layer::Solid => return None,
        Layer::Tint => (wgpu::BlendFactor::Dst, wgpu::BlendFactor::Zero),
        Layer::Shine => (wgpu::BlendFactor::One, wgpu::BlendFactor::One),
    };
    let mix = |src_factor, dst_factor| wgpu::BlendComponent {
        src_factor,
        dst_factor,
        operation: wgpu::BlendOperation::Add,
    };
    Some(wgpu::BlendState {
        color: mix(src_factor, dst_factor),
        alpha: mix(wgpu::BlendFactor::Zero, wgpu::BlendFactor::One),
    })
}

impl MeshPipelineSpec {
    fn describe(
        &self,
        module: &wgpu::ShaderModule,
        look: MaterialLook,
        features: Features,
        create: &mut dyn FnMut(&wgpu::RenderPipelineDescriptor<'_>),
    ) {
        let variant = look.variant;
        let mut constants = variant.constants().to_vec();
        if self.lit {
            constants.push(switch("COATED", look.coated));
            constants.extend(features.constants());
            constants.push(("LAYER", f64::from(look.layer as u8)));
        }
        let mut targets = self.targets.clone();
        for target in targets.iter_mut().flatten() {
            target.blend = blending(look.layer).or(target.blend);
        }
        let options = wgpu::PipelineCompilationOptions {
            constants: &constants,
            ..Default::default()
        };
        create(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: Some(&self.layout),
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
            fragment: (variant.masked || !self.targets.is_empty()).then(|| wgpu::FragmentState {
                module,
                entry_point: Some(self.fragment),
                compilation_options: options.clone(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        });
    }
}
