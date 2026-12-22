use zenith_core::graph::{ColorLoad, Pass, PassCx, PassError, PassIo, ResizeCx, TargetId};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::{Gpu, shader, wgpu};

use crate::render::{MASK_STEP, MagazineWorld, Stage};
use crate::shaders::MASK_PARTS;

pub const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MaskParams {
    pub search_taps: u32,
    pub filter_taps: u32,
    pub step: i32,
    pub pad: u32,
}

#[derive(Debug)]
pub struct MaskPass {
    pub mask: TargetId,
    pub depth: TargetId,
    shadow: wgpu::TextureView,
    layout: wgpu::BindGroupLayout,
    pipeline: RenderPipeline,
    params: TrackedBuffer,
    sampler: wgpu::Sampler,
    group: Option<wgpu::BindGroup>,
}

fn texture(binding: u32, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

impl MaskPass {
    pub fn new(gpu: &Gpu, (mask, depth): (TargetId, TargetId), stage: &Stage) -> Self {
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("magazine.mask"),
                entries: &[
                    texture(0, wgpu::TextureSampleType::Depth),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                        count: None,
                    },
                    texture(2, wgpu::TextureSampleType::Depth),
                    shader::uniform_entry(3, wgpu::ShaderStages::FRAGMENT),
                ],
            });
        let pipeline_layout =
            shader::pipeline_layout(gpu, "magazine.mask", &[stage.sheets_layout(), &layout]);
        let module = shader::module(gpu, "magazine.mask", &MASK_PARTS);
        let pipeline = shader::fullscreen_pipeline(
            gpu,
            &shader::FullscreenPipeline {
                label: "magazine.mask",
                layout: &pipeline_layout,
                module: &module,
                fragment_entry: "shadow_mask",
                formats: &[MASK_FORMAT],
                blend: None,
            },
        );
        Self {
            mask,
            depth,
            shadow: stage.shadow().clone(),
            layout,
            pipeline,
            params: gpu.uniform_buffer::<MaskParams>("magazine.mask"),
            sampler: stage.shadow_sampler().clone(),
            group: None,
        }
    }
}

impl Pass<MagazineWorld> for MaskPass {
    fn name(&self) -> &'static str {
        "magazine.mask"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.mask, ColorLoad::Clear(wgpu::Color::WHITE))
            .sample(self.depth);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let view = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        self.group = Some(cx.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("magazine.mask"),
            layout: &self.layout,
            entries: &[
                view(0, &self.shadow),
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                view(2, cx.view(self.depth)?),
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.params.as_entire_binding(),
                },
            ],
        }));
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &MagazineWorld) -> Result<(), PassError> {
        cx.gpu
            .queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&world.mask));
        let Some(group) = &self.group else {
            return Err(cx.fail("executed before resize built its bind group"));
        };
        let extent = cx.targets.extent(self.mask);
        let step = world.mask.step.max(1) as u32;
        let width = (extent.x * MASK_STEP as u32).div_ceil(step).min(extent.x);
        let height = (extent.y * MASK_STEP as u32).div_ceil(step).min(extent.y);
        let raster = cx.raster()?;
        raster.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, world.stage.sheets_group(), &[]);
        raster.set_bind_group(2, group, &[]);
        raster.fullscreen();
        Ok(())
    }
}
