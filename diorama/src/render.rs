use zenith_core::graph::{
    ColorLoad, Graph, Pass, PassCx, PassError, PassIo, ResizeCx, TargetDesc, TargetId, TargetSize,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer, TrackedTexture};
use zenith_core::{Gpu, shader, wgpu};

use crate::look::{Blend, Draw, MAX_SHEETS, SheetGpu, StageGpu};
use crate::slots::MAX_PICTURES;

const STAGE: &str = include_str!("stage.wgsl");
const SHEETS: &str = include_str!("sheets.wgsl");
const AIR: &str = include_str!("air.wgsl");
pub const SHEET_PARTS: [&str; 6] = [
    shader::GLOBALS,
    shader::FULLSCREEN,
    shader::COLOR,
    shader::MATH,
    STAGE,
    SHEETS,
];
pub const AIR_PARTS: [&str; 6] = [
    shader::GLOBALS,
    shader::FULLSCREEN,
    shader::COLOR,
    shader::MATH,
    STAGE,
    AIR,
];
const PAINT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const FRAGMENT: wgpu::ShaderStages = wgpu::ShaderStages::FRAGMENT;
const BOTH: wgpu::ShaderStages = wgpu::ShaderStages::VERTEX_FRAGMENT;

#[derive(Debug)]
pub struct DioramaWorld {
    pub stage: TrackedBuffer,
    pub sheets: TrackedBuffer,
    pub group: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    print_layout: wgpu::BindGroupLayout,
    prints: Vec<wgpu::BindGroup>,
    views: Vec<[wgpu::TextureView; 3]>,
    blank: wgpu::TextureView,
    pub draws: Vec<Draw>,
    _blank: TrackedTexture,
}

fn blank(gpu: &Gpu) -> TrackedTexture {
    let texture = gpu.texture(
        &wgpu::TextureDescriptor {
            label: Some("diorama.blank"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        MemoryCategory::Textures,
    );
    gpu.queue.write_texture(
        texture.as_image_copy(),
        &[0; 4],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        texture.size(),
    );
    texture
}

fn layout(gpu: &Gpu, label: &str, entries: &[wgpu::BindGroupLayoutEntry]) -> wgpu::BindGroupLayout {
    gpu.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries,
        })
}

impl DioramaWorld {
    pub fn new(gpu: &Gpu) -> Self {
        let stage = gpu.uniform_buffer::<StageGpu>("diorama.stage");
        let sheets = gpu.buffer(
            "diorama.sheets",
            (size_of::<SheetGpu>() * MAX_SHEETS) as u64,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            MemoryCategory::Buffers,
        );
        let stage_layout = layout(
            gpu,
            "diorama.stage",
            &[
                shader::uniform_entry(0, BOTH),
                shader::storage_entry(1, BOTH, true),
            ],
        );
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("diorama.stage"),
            layout: &stage_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: stage.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: sheets.as_entire_binding(),
                },
            ],
        });
        let print_layout = layout(
            gpu,
            "diorama.print",
            &[
                shader::texture_entry(0, FRAGMENT),
                shader::texture_entry(1, FRAGMENT),
                shader::texture_entry(2, FRAGMENT),
            ],
        );
        let blank_texture = blank(gpu);
        let blank = blank_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut world = Self {
            stage,
            sheets,
            group,
            layout: stage_layout,
            print_layout,
            prints: Vec::with_capacity(MAX_PICTURES as usize),
            views: Vec::with_capacity(MAX_PICTURES as usize),
            blank,
            draws: Vec::with_capacity(MAX_SHEETS),
            _blank: blank_texture,
        };
        for _ in 0..MAX_PICTURES {
            let views = [(); 3].map(|()| world.blank.clone());
            world.prints.push(world.print(gpu, &views));
            world.views.push(views);
        }
        world
    }

    fn print(
        &self,
        gpu: &Gpu,
        [picture, mask, surface]: &[wgpu::TextureView; 3],
    ) -> wgpu::BindGroup {
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("diorama.print"),
            layout: &self.print_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(picture),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(mask),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(surface),
                },
            ],
        })
    }

    pub fn set_prints<'a>(
        &mut self,
        gpu: &Gpu,
        views: impl Fn(u32) -> [Option<&'a wgpu::TextureView>; 3],
    ) {
        for picture in 0..MAX_PICTURES {
            let bound = views(picture).map(|view| view.unwrap_or(&self.blank).clone());
            let index = picture as usize;
            if self.views[index] == bound {
                continue;
            }
            self.prints[index] = self.print(gpu, &bound);
            self.views[index] = bound;
        }
    }
}

#[derive(Debug)]
struct SheetsPass {
    paint: TargetId,
    wall: RenderPipeline,
    shadow: RenderPipeline,
    sheets: [RenderPipeline; Blend::ALL.len()],
}

impl SheetsPass {
    fn new(gpu: &Gpu, world: &DioramaWorld, paint: TargetId) -> Self {
        let module = shader::module(gpu, "diorama.sheets", &SHEET_PARTS);
        let groups =
            shader::pipeline_layout(gpu, "diorama.sheets", &[&world.layout, &world.print_layout]);
        let sheet = |label, vertex, fragment, blend| {
            shader::mesh_pipeline(
                gpu,
                &shader::MeshPipeline {
                    label,
                    layout: &groups,
                    module: &module,
                    vertex_entry: vertex,
                    fragment_entry: fragment,
                    buffers: &[],
                    format: PAINT_FORMAT,
                    samples: 1,
                    depth: None,
                    cull: None,
                    blend: Some(blend),
                },
            )
        };
        Self {
            paint,
            wall: shader::fullscreen_pipeline(
                gpu,
                &shader::FullscreenPipeline {
                    label: "diorama.wall",
                    layout: &shader::pipeline_layout(gpu, "diorama.wall", &[&world.layout]),
                    module: &module,
                    fragment_entry: "fs_wall",
                    formats: &[PAINT_FORMAT],
                    blend: None,
                },
            ),
            shadow: sheet(
                "diorama.shadow",
                "vs_shadow",
                "fs_shadow",
                Blend::Over.state(),
            ),
            sheets: Blend::ALL
                .map(|blend| sheet("diorama.sheet", "vs_sheet", "fs_sheet", blend.state())),
        }
    }
}

impl Pass<DioramaWorld> for SheetsPass {
    fn name(&self) -> &'static str {
        "diorama.sheets"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.paint, ColorLoad::Clear(wgpu::Color::BLACK));
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &DioramaWorld) -> Result<(), PassError> {
        let raster = cx.raster()?;
        raster.set_bind_group(1, &world.group, &[]);
        raster.set_pipeline(self.wall.get()?);
        raster.fullscreen();
        for (index, draw) in world.draws.iter().enumerate() {
            let index = index as u32;
            raster.set_bind_group(2, &world.prints[draw.picture as usize], &[]);
            if draw.shadowed {
                raster.set_pipeline(self.shadow.get()?);
                raster.draw(0..6, index..index + 1);
            }
            raster.set_pipeline(self.sheets[draw.blend as usize].get()?);
            raster.draw(0..6, index..index + 1);
        }
        Ok(())
    }
}

#[derive(Debug)]
struct AirPass {
    paint: TargetId,
    layout: wgpu::BindGroupLayout,
    pipeline: RenderPipeline,
    group: Option<wgpu::BindGroup>,
}

impl AirPass {
    fn new(gpu: &Gpu, world: &DioramaWorld, paint: TargetId, output: wgpu::TextureFormat) -> Self {
        let layout = layout(gpu, "diorama.air", &[shader::texture_entry(0, FRAGMENT)]);
        Self {
            paint,
            pipeline: shader::fullscreen_pipeline(
                gpu,
                &shader::FullscreenPipeline {
                    label: "diorama.air",
                    layout: &shader::pipeline_layout(gpu, "diorama.air", &[&world.layout, &layout]),
                    module: &shader::module(gpu, "diorama.air", &AIR_PARTS),
                    fragment_entry: if output.has_srgb_suffix() {
                        "fs_linear"
                    } else {
                        "fs_encoded"
                    },
                    formats: &[output],
                    blend: None,
                },
            ),
            layout,
            group: None,
        }
    }
}

impl Pass<DioramaWorld> for AirPass {
    fn name(&self) -> &'static str {
        "diorama.air"
    }

    fn declare(&self, io: &mut PassIo) {
        io.sample(self.paint)
            .output(ColorLoad::Clear(wgpu::Color::BLACK));
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.group = Some(cx.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("diorama.air"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(cx.view(self.paint)?),
            }],
        }));
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &DioramaWorld) -> Result<(), PassError> {
        let Some(group) = &self.group else {
            return Err(cx.fail("the paint is bound by the first resize"));
        };
        let raster = cx.raster()?;
        raster.set_bind_group(1, &world.group, &[]);
        raster.set_bind_group(2, group, &[]);
        raster.set_pipeline(self.pipeline.get()?);
        raster.fullscreen();
        Ok(())
    }
}

pub fn add_passes(graph: &mut Graph<DioramaWorld>, gpu: &Gpu, world: &DioramaWorld) {
    let paint = graph.transient(TargetDesc::new(
        "diorama.paint",
        PAINT_FORMAT,
        TargetSize::Render(1.0),
    ));
    graph.add_pass(SheetsPass::new(gpu, world, paint));
    graph.add_pass(AirPass::new(gpu, world, paint, graph.output_format()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_diorama_shaders_are_valid_wgsl() {
        shader::check_wgsl("diorama.sheets", &SHEET_PARTS).unwrap();
        shader::check_wgsl("diorama.air", &AIR_PARTS).unwrap();
    }
}
