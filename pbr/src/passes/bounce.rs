use zenith_core::graph::{ColorLoad, Pass, PassCx, PassError, PassIo, ResizeCx, TargetId};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::shader::{self, FullscreenPipeline};
use zenith_core::{Gpu, wgpu};

use super::PbrTargets;
use crate::layouts::{entry, texture_entry};
use crate::scene::{PbrScene, PbrWorld};
use crate::shaders::{BOUNCE, NO_PROGRAM, traced_parts, with_program};

pub(crate) const BOUNCE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[derive(Debug)]
pub struct BouncePass {
    name: &'static str,
    inputs: PbrTargets,
    found: Option<TargetId>,
    output: TargetId,
    layout: wgpu::BindGroupLayout,
    pipeline: RenderPipeline,
    group: Option<wgpu::BindGroup>,
}

impl BouncePass {
    pub(crate) fn new(
        gpu: &Gpu,
        scene: &PbrScene,
        rays: &wgpu::BindGroupLayout,
        inputs: PbrTargets,
        found: Option<TargetId>,
        output: TargetId,
    ) -> Self {
        let (name, fragment_entry) = match found {
            None => ("pbr.bounce", "fs_bounce"),
            Some(_) => ("pbr.bounce.settle", "fs_settle"),
        };
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let flat = wgpu::TextureViewDimension::D2;
        let entries = [
            texture_entry(6, fragment, wgpu::TextureSampleType::Depth, flat),
            shader::texture_entry(7, fragment),
            shader::texture_entry(8, fragment),
        ];
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("pbr.bounce"),
                entries: if found.is_some() {
                    &entries
                } else {
                    &entries[..2]
                },
            });
        let layouts = &scene.layouts;
        let pipeline_layout = shader::pipeline_layout(
            gpu,
            "pbr.bounce",
            &[&layouts.geometry, &layout, &layouts.lighting, rays],
        );
        let module = shader::module(
            gpu,
            "pbr.bounce",
            &with_program(&traced_parts(BOUNCE), NO_PROGRAM),
        );
        let pipeline = shader::fullscreen_pipeline(
            gpu,
            &FullscreenPipeline {
                label: name,
                layout: &pipeline_layout,
                module: &module,
                fragment_entry,
                formats: &[BOUNCE_FORMAT],
                blend: None,
            },
        );
        Self {
            name,
            inputs,
            found,
            output,
            layout,
            pipeline,
            group: None,
        }
    }
}

impl<W: PbrWorld> Pass<W> for BouncePass {
    fn name(&self) -> &'static str {
        self.name
    }

    fn declare(&self, io: &mut PassIo) {
        io.sample(self.inputs.depth)
            .sample(self.inputs.view_normals_roughness)
            .color(self.output, ColorLoad::Clear(wgpu::Color::TRANSPARENT));
        if let Some(found) = self.found {
            io.sample(found);
        }
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let view = |target| wgpu::BindingResource::TextureView(cx.targets.view(target));
        let mut entries = vec![
            entry(6, view(self.inputs.depth)),
            entry(7, view(self.inputs.view_normals_roughness)),
        ];
        entries.extend(self.found.map(|found| entry(8, view(found))));
        self.group = Some(cx.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pbr.bounce"),
            layout: &self.layout,
            entries: &entries,
        }));
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let scene = world.pbr();
        if !scene.tracing.bounce {
            return Ok(());
        }
        let rays = scene.rays.as_ref().and_then(|rays| rays.group.as_ref());
        let (Some(group), Some(rays)) = (&self.group, rays) else {
            return Err(cx.fail("executed before the scene was prepared"));
        };
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, &scene.geometry_group, &[]);
        raster.set_bind_group(2, group, &[]);
        raster.set_bind_group(3, &scene.lighting_group, &[]);
        raster.set_bind_group(4, rays, &[]);
        raster.fullscreen();
        Ok(())
    }
}
