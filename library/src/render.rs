use zenith_core::graph::{
    ColorLoad, DepthLoad, Dest, Graph, Pass, PassCx, PassError, PassIo, TargetDesc, TargetId,
    TargetSize,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::texture::GpuTexture;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, shader, wgpu};

use crate::case::{Mesh, Vertex};
use crate::cloth::Cloths;
use crate::row::{Draw, MAX_VOLUMES, StageGpu, VolumeGpu};
use crate::slots::{MAX_CASES, PRINTS};

const STAGE: &str = include_str!("shaders/stage.wgsl");
pub const CASE_PARTS: [&str; 5] = [
    shader::GLOBALS,
    shader::COLOR,
    shader::MATH,
    STAGE,
    include_str!("shaders/volume.wgsl"),
];
pub const FLOOR_PARTS: [&str; 3] = [shader::GLOBALS, STAGE, include_str!("shaders/floor.wgsl")];
const SAMPLES: u32 = 4;
const FRAGMENT: wgpu::ShaderStages = wgpu::ShaderStages::FRAGMENT;
const BOTH: wgpu::ShaderStages = wgpu::ShaderStages::VERTEX_FRAGMENT;
const BLANK_COLOUR: [u8; 4] = [255; 4];
const BLANK_RELIEF: [u8; 4] = [0, 128, 0, 255];
const PRINT_COUNT: usize = PRINTS as usize;

type PrintViews = [wgpu::TextureView; PRINT_COUNT];

#[derive(Debug)]
pub struct LibraryWorld {
    pub stage: TrackedBuffer,
    pub volumes: TrackedBuffer,
    pub draws: Vec<Draw>,
    pub cloths: Cloths,
    vertices: TrackedBuffer,
    indices: TrackedBuffer,
    cases: Vec<std::ops::Range<u32>>,
    stage_group: wgpu::BindGroup,
    layouts: [wgpu::BindGroupLayout; 3],
    cloth_groups: Vec<wgpu::BindGroup>,
    prints: Vec<wgpu::BindGroup>,
    views: Vec<PrintViews>,
    blanks: [GpuTexture; 2],
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn view_entry(binding: usize, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding: binding as u32,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

fn sampler(gpu: &Gpu, label: &str, mode: wgpu::AddressMode, anisotropy: u16) -> wgpu::Sampler {
    gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u: mode,
        address_mode_v: mode,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: anisotropy,
        ..Default::default()
    })
}

fn print_group(gpu: &Gpu, layout: &wgpu::BindGroupLayout, views: &PrintViews) -> wgpu::BindGroup {
    let entries: [wgpu::BindGroupEntry<'_>; PRINT_COUNT] =
        std::array::from_fn(|index| view_entry(index, &views[index]));
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("library.prints"),
        layout,
        entries: &entries,
    })
}

impl LibraryWorld {
    pub fn new(gpu: &Gpu) -> Self {
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            gpu.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some(label),
                    entries,
                })
        };
        let layouts = [
            layout(
                "library.stage",
                &[
                    shader::uniform_entry(0, BOTH),
                    shader::storage_entry(1, BOTH, true),
                ],
            ),
            layout(
                "library.prints",
                &std::array::from_fn::<_, PRINT_COUNT, _>(|binding| {
                    shader::texture_entry(binding as u32, FRAGMENT)
                }),
            ),
            layout(
                "library.cloth",
                &[
                    shader::texture_entry(0, FRAGMENT),
                    sampler_entry(1),
                    sampler_entry(2),
                ],
            ),
        ];
        let stage = gpu.uniform_buffer::<StageGpu>("library.stage");
        let volumes = gpu.buffer(
            "library.volumes",
            (size_of::<VolumeGpu>() * MAX_VOLUMES) as u64,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            MemoryCategory::Buffers,
        );
        let stage_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("library.stage"),
            layout: &layouts[0],
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: stage.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: volumes.as_entire_binding(),
                },
            ],
        });
        let cloths = Cloths::new(gpu);
        let print_sampler = sampler(gpu, "library.print", wgpu::AddressMode::ClampToEdge, 16);
        let cloth_sampler = sampler(gpu, "library.cloth", wgpu::AddressMode::Repeat, 4);
        let cloth_groups = cloths
            .views
            .iter()
            .map(|view| {
                gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("library.cloth"),
                    layout: &layouts[2],
                    entries: &[
                        view_entry(0, view),
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&print_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&cloth_sampler),
                        },
                    ],
                })
            })
            .collect();
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let blanks = [
            GpuTexture::solid(gpu, "library.blank", format, BLANK_COLOUR),
            GpuTexture::solid(gpu, "library.flat", format, BLANK_RELIEF),
        ];
        let blank: PrintViews = std::array::from_fn(|index| blanks[index % 2].view.clone());
        let mesh = Mesh::new();
        Self {
            stage,
            volumes,
            draws: Vec::with_capacity(MAX_VOLUMES),
            cloths,
            vertices: gpu.buffer_init(
                "library.vertices",
                bytemuck::cast_slice(&mesh.vertices),
                wgpu::BufferUsages::VERTEX,
                MemoryCategory::Buffers,
            ),
            indices: gpu.buffer_init(
                "library.indices",
                bytemuck::cast_slice(&mesh.indices),
                wgpu::BufferUsages::INDEX,
                MemoryCategory::Buffers,
            ),
            cases: mesh.cases,
            stage_group,
            cloth_groups,
            prints: (0..MAX_CASES)
                .map(|_| print_group(gpu, &layouts[1], &blank))
                .collect(),
            views: (0..MAX_CASES).map(|_| blank.clone()).collect(),
            layouts,
            blanks,
        }
    }

    pub fn set_prints<'a>(
        &mut self,
        gpu: &Gpu,
        view: impl Fn(u32) -> Option<&'a wgpu::TextureView>,
    ) {
        for case in 0..MAX_CASES {
            let found = |index: usize| {
                view(case * PRINTS + index as u32).unwrap_or(&self.blanks[index % 2].view)
            };
            let own = case as usize;
            if self.views[own]
                .iter()
                .enumerate()
                .all(|(index, bound)| bound == found(index))
            {
                continue;
            }
            let bound: PrintViews = std::array::from_fn(|index| found(index).clone());
            self.prints[own] = print_group(gpu, &self.layouts[1], &bound);
            self.views[own] = bound;
        }
    }
}

#[derive(Debug)]
struct RowPass {
    color: TargetId,
    depth: TargetId,
    floor: RenderPipeline,
    case: RenderPipeline,
}

impl Pass<LibraryWorld> for RowPass {
    fn name(&self) -> &'static str {
        "library.row"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color_resolved(
            self.color,
            Dest::Output,
            ColorLoad::Clear(wgpu::Color::TRANSPARENT),
        )
        .depth(
            self.depth,
            DepthLoad::Clear(zenith_core::camera::DEPTH_CLEAR),
        );
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &LibraryWorld) -> Result<(), PassError> {
        let raster = cx.raster()?;
        raster.set_bind_group(1, &world.stage_group, &[]);
        raster.set_pipeline(self.floor.get()?);
        raster.draw(0..6, 0..world.draws.len() as u32);
        raster.set_pipeline(self.case.get()?);
        raster.set_vertex_buffer(0, world.vertices.slice(..));
        raster.set_index_buffer(world.indices.slice(..), wgpu::IndexFormat::Uint32);
        for (index, draw) in (0u32..).zip(&world.draws) {
            raster.set_bind_group(2, &world.prints[draw.slot as usize], &[]);
            raster.set_bind_group(3, &world.cloth_groups[draw.material as usize], &[]);
            let case = world.cases[usize::from(!draw.round)].clone();
            raster.draw_indexed(case, 0, index..index + 1);
        }
        Ok(())
    }
}

pub fn add_passes(graph: &mut Graph<LibraryWorld>, gpu: &Gpu, world: &LibraryWorld) {
    let output = graph.output_format();
    let color = graph.transient(
        TargetDesc::new("library.color", output, TargetSize::Output(1.0)).samples(SAMPLES),
    );
    let depth = graph
        .transient(TargetDesc::depth("library.depth", TargetSize::Output(1.0)).samples(SAMPLES));
    let [stage, prints, cloth] = &world.layouts;
    let floor_module = shader::module(gpu, "library.floor", &FLOOR_PARTS);
    let case_module = shader::module(gpu, "library.case", &CASE_PARTS);
    let attributes = wgpu::vertex_attr_array![
        0 => Float32x4, 1 => Float32x4, 2 => Float32x2, 3 => Uint32, 4 => Float32
    ];
    graph.add_pass(RowPass {
        color,
        depth,
        floor: shader::mesh_pipeline(
            gpu,
            &shader::MeshPipeline {
                label: "library.floor",
                layout: &shader::pipeline_layout(gpu, "library.floor", &[stage]),
                module: &floor_module,
                vertex_entry: "vs_floor",
                fragment_entry: "fs_floor",
                buffers: &[],
                format: output,
                samples: SAMPLES,
                depth: Some(shader::reverse_z_depth(false)),
                cull: None,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            },
        ),
        case: shader::mesh_pipeline(
            gpu,
            &shader::MeshPipeline {
                label: "library.case",
                layout: &shader::pipeline_layout(gpu, "library.case", &[stage, prints, cloth]),
                module: &case_module,
                vertex_entry: "vs_case",
                fragment_entry: if output.has_srgb_suffix() {
                    "fs_linear"
                } else {
                    "fs_encoded"
                },
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
                format: output,
                samples: SAMPLES,
                depth: Some(shader::reverse_z_depth(true)),
                cull: None,
                blend: None,
            },
        ),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_shaders_are_valid_wgsl() {
        shader::check_wgsl("library.case", &CASE_PARTS).unwrap();
        shader::check_wgsl("library.floor", &FLOOR_PARTS).unwrap();
        shader::check_wgsl("library.cloth", &crate::cloth::PARTS).unwrap();
    }
}
