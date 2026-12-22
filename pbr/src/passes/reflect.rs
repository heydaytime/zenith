use zenith_core::graph::{ColorLoad, Pass, PassCx, PassError, PassIo, ResizeCx, TargetId};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::shader::{self, FullscreenPipeline};
use zenith_core::{Gpu, wgpu};

use super::PbrTargets;
use crate::scene::{PbrScene, PbrWorld};
use crate::shaders::REFLECT_PARTS;

const FRAGMENT: wgpu::ShaderStages = wgpu::ShaderStages::FRAGMENT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Input {
    Color(TargetId),
    Depth(TargetId),
}

impl Input {
    fn target(self) -> TargetId {
        let (Self::Color(target) | Self::Depth(target)) = self;
        target
    }

    fn entry(self, binding: u32) -> wgpu::BindGroupLayoutEntry {
        match self {
            Self::Color(_) => shader::texture_entry(binding, FRAGMENT),
            Self::Depth(_) => wgpu::BindGroupLayoutEntry {
                binding,
                visibility: FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        }
    }
}

#[derive(Debug)]
pub struct ReflectStage {
    name: &'static str,
    inputs: Vec<(u32, Input)>,
    output: TargetId,
    layout: wgpu::BindGroupLayout,
    pipeline: RenderPipeline,
    group: Option<wgpu::BindGroup>,
}

impl ReflectStage {
    fn new(
        gpu: &Gpu,
        scene: &PbrScene,
        name: &'static str,
        entry: &'static str,
        inputs: Vec<(u32, Input)>,
        output: (TargetId, wgpu::TextureFormat),
    ) -> Self {
        let entries: Vec<_> = inputs
            .iter()
            .map(|(binding, input)| input.entry(*binding))
            .collect();
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(name),
                entries: &entries,
            });
        let pipeline_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(name),
                bind_group_layouts: &[
                    Some(&gpu.globals_layout),
                    Some(&layout),
                    None,
                    Some(&scene.layouts.lighting),
                ],
                immediate_size: 0,
            });
        let module = shader::module(gpu, name, &REFLECT_PARTS);
        let pipeline = shader::fullscreen_pipeline(
            gpu,
            &FullscreenPipeline {
                label: name,
                layout: &pipeline_layout,
                module: &module,
                fragment_entry: entry,
                formats: &[output.1],
                blend: None,
            },
        );
        Self {
            name,
            inputs,
            output: output.0,
            layout,
            pipeline,
            group: None,
        }
    }

    pub fn trace(gpu: &Gpu, scene: &PbrScene, inputs: PbrTargets, output: TargetId) -> Self {
        Self::new(
            gpu,
            scene,
            "pbr.reflect.trace",
            "fs_trace",
            vec![
                (1, Input::Depth(inputs.depth)),
                (2, Input::Color(inputs.view_normals_roughness)),
            ],
            (output, wgpu::TextureFormat::Rgba16Float),
        )
    }

    pub fn resolve(
        gpu: &Gpu,
        scene: &PbrScene,
        inputs: PbrTargets,
        traced: TargetId,
        output: TargetId,
    ) -> Self {
        Self::new(
            gpu,
            scene,
            "pbr.reflect",
            "fs_reflect",
            vec![
                (0, Input::Color(inputs.color)),
                (1, Input::Depth(inputs.depth)),
                (2, Input::Color(inputs.view_normals_roughness)),
                (3, Input::Color(traced)),
            ],
            (output, gpu.hdr_format()),
        )
    }
}

impl<W: PbrWorld> Pass<W> for ReflectStage {
    fn name(&self) -> &'static str {
        self.name
    }

    fn declare(&self, io: &mut PassIo) {
        for (_, input) in &self.inputs {
            io.sample(input.target());
        }
        io.color(self.output, ColorLoad::Clear(wgpu::Color::TRANSPARENT));
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let entries: Vec<_> = self
            .inputs
            .iter()
            .map(|(binding, input)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: wgpu::BindingResource::TextureView(cx.targets.view(input.target())),
            })
            .collect();
        self.group = Some(cx.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(self.name),
            layout: &self.layout,
            entries: &entries,
        }));
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let group = self.group.as_ref().ok_or_else(|| PassError::Failed {
            pass: self.name,
            message: "executed before resize bound the scene targets".to_owned(),
        })?;
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.set_bind_group(3, &world.pbr().lighting_group, &[]);
        raster.fullscreen();
        Ok(())
    }
}
