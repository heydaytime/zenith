use zenith_core::camera::DEPTH_FORMAT;
use zenith_core::graph::{
    ColorLoad, DepthLoad, Graph, Pass, PassCx, PassError, PassHandle, PassIo, Raster, ResizeCx,
    TargetDesc, TargetId, TargetSize,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer, TrackedTexture};
use zenith_core::{Gpu, ZenithError, shader, wgpu};
use zenith_post::{
    AoInputs, AoSettings, DEFAULT_BLOOM_LEVELS, DofSettings, FinishSettings, Gtao, PostStack,
    SURFACE_VELOCITY_FORMAT, Taa, TaaSettings,
};

use crate::book::MAX_SHEETS;
use crate::env::Environment;
use crate::mask::{MASK_FORMAT, MaskParams, MaskPass};
use crate::mesh::{SheetMesh, Span};
use crate::packing::{SceneGpu, SheetGpu};
use crate::shaders::{GEOMETRY_PARTS, LIT_PARTS};

pub const SHADOW_SIZE: u32 = 2048;
const REFLECTION_SCALE: f32 = 0.5;
const REFLECTION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const TABLE_VERTICES: u32 = 6;
pub const MASK_STEP: i32 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PostLook {
    pub finish: FinishSettings,
    pub taa: TaaSettings,
    pub dof: DofSettings,
    pub ao: AoSettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variant {
    pub dof: bool,
    pub ao: bool,
}

impl Variant {
    pub const COUNT: usize = 4;

    pub const fn index(self) -> usize {
        2 * self.dof as usize + self.ao as usize
    }
}

#[derive(Debug)]
pub struct Stage {
    vertices: TrackedBuffer,
    indices: TrackedBuffer,
    pub scene: TrackedBuffer,
    pub sheets: TrackedBuffer,
    pub previous: TrackedBuffer,
    sheets_layout: wgpu::BindGroupLayout,
    sheets_group: wgpu::BindGroup,
    lighting_layout: wgpu::BindGroupLayout,
    print_layout: wgpu::BindGroupLayout,
    print_groups: Vec<wgpu::BindGroup>,
    print_views: Vec<[wgpu::TextureView; 2]>,
    shadow_sampler: wgpu::Sampler,
    print_sampler: wgpu::Sampler,
    blank: wgpu::TextureView,
    shadow: wgpu::TextureView,
    pub env: Environment,
    _blank: TrackedTexture,
    _shadow: TrackedTexture,
}

#[derive(Debug)]
pub struct MagazineWorld {
    pub stage: Stage,
    pub post: PostLook,
    pub mask: MaskParams,
    pub sheet_count: u32,
    pub spans: [Span; MAX_SHEETS],
    pub redraw_shadow: bool,
    pub reflect: bool,
}

impl MagazineWorld {
    fn spans(&self) -> &[Span] {
        &self.spans[..self.sheet_count as usize]
    }
}

fn draw_runs(raster: &mut Raster<'_>, spans: &[Span]) {
    let mut first = 0;
    while let Some(&span) = spans.get(first) {
        let end = spans[first..]
            .iter()
            .position(|other| *other != span)
            .map_or(spans.len(), |run| first + run);
        raster.draw_indexed(span.indices(), 0, first as u32..end as u32);
        first = end;
    }
}

fn storage(binding: u32) -> wgpu::BindGroupLayoutEntry {
    shader::storage_entry(binding, wgpu::ShaderStages::VERTEX_FRAGMENT, true)
}

fn texture(
    binding: u32,
    sample_type: wgpu::TextureSampleType,
    dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: dimension,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler(binding: u32, kind: wgpu::SamplerBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(kind),
        count: None,
    }
}

fn layout(gpu: &Gpu, label: &str, entries: &[wgpu::BindGroupLayoutEntry]) -> wgpu::BindGroupLayout {
    gpu.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries,
        })
}

fn view_entry(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

fn sampler_entry(binding: u32, sampler: &wgpu::Sampler) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::Sampler(sampler),
    }
}

impl Stage {
    pub fn new(gpu: &Gpu) -> Self {
        let mesh = SheetMesh::sheet();
        let vertices = gpu.buffer_init(
            "magazine.vertices",
            bytemuck::cast_slice(&mesh.vertices),
            wgpu::BufferUsages::VERTEX,
            MemoryCategory::Meshes,
        );
        let indices = gpu.buffer_init(
            "magazine.indices",
            bytemuck::cast_slice(&mesh.indices),
            wgpu::BufferUsages::INDEX,
            MemoryCategory::Meshes,
        );
        let scene = gpu.uniform_buffer::<SceneGpu>("magazine.scene");
        let sheet_bytes = (size_of::<SheetGpu>() * MAX_SHEETS) as u64;
        let storage_usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let sheets = gpu.buffer(
            "magazine.sheets",
            sheet_bytes,
            storage_usage,
            MemoryCategory::Buffers,
        );
        let previous = gpu.buffer(
            "magazine.sheets.previous",
            sheet_bytes,
            storage_usage,
            MemoryCategory::Buffers,
        );
        let sheets_layout = layout(
            gpu,
            "magazine.sheets",
            &[
                shader::uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                storage(1),
                storage(2),
            ],
        );
        let sheets_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("magazine.sheets"),
            layout: &sheets_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: scene.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: sheets.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: previous.as_entire_binding(),
                },
            ],
        });
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let flat = wgpu::TextureViewDimension::D2;
        let cube = wgpu::TextureViewDimension::Cube;
        let lighting_layout = layout(
            gpu,
            "magazine.lighting",
            &[
                texture(0, wgpu::TextureSampleType::Depth, flat),
                sampler(1, wgpu::SamplerBindingType::Comparison),
                texture(2, float, cube),
                texture(3, float, cube),
                texture(4, float, flat),
                texture(5, float, flat),
                sampler(6, wgpu::SamplerBindingType::Filtering),
                texture(7, float, flat),
            ],
        );
        let print_layout = layout(
            gpu,
            "magazine.print",
            &[texture(0, float, flat), texture(1, float, flat)],
        );
        let shadow_sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("magazine.shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let print_sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("magazine.print"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            ..Default::default()
        });
        let blank_texture = gpu.texture(
            &wgpu::TextureDescriptor {
                label: Some("magazine.blank"),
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
            blank_texture.as_image_copy(),
            &[255; 4],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            blank_texture.size(),
        );
        let blank = blank_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_texture = gpu.texture(
            &wgpu::TextureDescriptor {
                label: Some("magazine.shadow"),
                size: wgpu::Extent3d {
                    width: SHADOW_SIZE,
                    height: SHADOW_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            MemoryCategory::RenderTargets,
        );
        let shadow = shadow_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut stage = Self {
            vertices,
            indices,
            scene,
            sheets,
            previous,
            sheets_layout,
            sheets_group,
            lighting_layout,
            print_layout,
            print_groups: Vec::with_capacity(MAX_SHEETS),
            print_views: Vec::with_capacity(MAX_SHEETS),
            shadow_sampler,
            print_sampler,
            blank,
            shadow,
            env: Environment::new(gpu),
            _blank: blank_texture,
            _shadow: shadow_texture,
        };
        for _ in 0..MAX_SHEETS {
            let views = [stage.blank.clone(), stage.blank.clone()];
            let group = stage.print_group(gpu, &views);
            stage.print_groups.push(group);
            stage.print_views.push(views);
        }
        stage
    }

    fn print_group(&self, gpu: &Gpu, [top, bottom]: &[wgpu::TextureView; 2]) -> wgpu::BindGroup {
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("magazine.print"),
            layout: &self.print_layout,
            entries: &[view_entry(0, top), view_entry(1, bottom)],
        })
    }

    pub fn set_prints<'a>(
        &mut self,
        gpu: &Gpu,
        views: impl Fn(usize) -> [&'a wgpu::TextureView; 2],
    ) {
        for sheet in 0..MAX_SHEETS {
            let [top, bottom] = views(sheet);
            let bound = &self.print_views[sheet];
            if bound[0] == *top && bound[1] == *bottom {
                continue;
            }
            let views = [top.clone(), bottom.clone()];
            self.print_groups[sheet] = self.print_group(gpu, &views);
            self.print_views[sheet] = views;
        }
    }

    pub fn blank(&self) -> &wgpu::TextureView {
        &self.blank
    }

    pub fn shadow(&self) -> &wgpu::TextureView {
        &self.shadow
    }

    pub fn shadow_sampler(&self) -> &wgpu::Sampler {
        &self.shadow_sampler
    }

    pub fn sheets_layout(&self) -> &wgpu::BindGroupLayout {
        &self.sheets_layout
    }

    pub fn sheets_group(&self) -> &wgpu::BindGroup {
        &self.sheets_group
    }

    fn lighting_group(
        &self,
        gpu: &Gpu,
        mask: &wgpu::TextureView,
        ao: &wgpu::TextureView,
        reflection: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("magazine.lighting"),
            layout: &self.lighting_layout,
            entries: &[
                view_entry(0, &self.shadow),
                sampler_entry(1, &self.shadow_sampler),
                view_entry(2, &self.env.specular),
                view_entry(3, &self.env.irradiance),
                view_entry(4, ao),
                view_entry(5, reflection),
                sampler_entry(6, &self.print_sampler),
                view_entry(7, mask),
            ],
        })
    }

    fn bind_sheets(&self, raster: &mut wgpu::RenderPass<'_>) {
        raster.set_bind_group(1, &self.sheets_group, &[]);
        raster.set_vertex_buffer(0, self.vertices.slice(..));
        raster.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
    }
}

const VERTEX_LAYOUT: [Option<wgpu::VertexBufferLayout<'static>>; 1] =
    [Some(wgpu::VertexBufferLayout {
        array_stride: 16,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 0,
            shader_location: 0,
        }],
    })];

struct PipelineSpec<'a> {
    label: &'a str,
    layout: &'a wgpu::PipelineLayout,
    module: &'a wgpu::ShaderModule,
    vertex: &'a str,
    fragment: Option<(&'a str, wgpu::TextureFormat)>,
    sheets: bool,
    depth: wgpu::DepthStencilState,
    constants: &'a [(&'a str, f64)],
    colors: wgpu::ColorWrites,
}

fn pipeline(gpu: &Gpu, spec: &PipelineSpec<'_>) -> RenderPipeline {
    let buffers: &[Option<wgpu::VertexBufferLayout<'_>>] =
        if spec.sheets { &VERTEX_LAYOUT } else { &[] };
    let options = wgpu::PipelineCompilationOptions {
        constants: spec.constants,
        ..Default::default()
    };
    let targets = spec.fragment.map(|(_, format)| {
        [Some(wgpu::ColorTargetState {
            format,
            blend: None,
            write_mask: spec.colors,
        })]
    });
    gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(spec.label),
        layout: Some(spec.layout),
        vertex: wgpu::VertexState {
            module: spec.module,
            entry_point: Some(spec.vertex),
            compilation_options: options.clone(),
            buffers,
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(spec.depth.clone()),
        multisample: wgpu::MultisampleState::default(),
        fragment: match (&spec.fragment, &targets) {
            (Some((entry, _)), Some(targets)) => Some(wgpu::FragmentState {
                module: spec.module,
                entry_point: Some(entry),
                compilation_options: options,
                targets,
            }),
            _ => None,
        },
        multiview_mask: None,
        cache: None,
    })
}

#[derive(Debug)]
struct ShadowPass {
    pipeline: RenderPipeline,
}

impl Pass<MagazineWorld> for ShadowPass {
    fn name(&self) -> &'static str {
        "magazine.shadow"
    }

    fn declare(&self, io: &mut PassIo) {
        io.encoder();
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &MagazineWorld) -> Result<(), PassError> {
        if !world.redraw_shadow {
            return Ok(());
        }
        let stage = &world.stage;
        let mut raster = cx.encoder()?.render_pass(
            "magazine.shadow",
            &[],
            Some(wgpu::RenderPassDepthStencilAttachment {
                view: &stage.shadow,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
        );
        raster.set_pipeline(self.pipeline.get()?);
        stage.bind_sheets(&mut raster);
        raster.draw_indexed(Span::ALL.indices(), 0, 0..world.sheet_count);
        Ok(())
    }
}

#[derive(Debug)]
struct MotionPass {
    depth: TargetId,
    velocity: TargetId,
    sheets: RenderPipeline,
    table: RenderPipeline,
}

impl Pass<MagazineWorld> for MotionPass {
    fn name(&self) -> &'static str {
        "magazine.motion"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.velocity, ColorLoad::Clear(wgpu::Color::TRANSPARENT))
            .depth(
                self.depth,
                DepthLoad::Clear(zenith_core::camera::DEPTH_CLEAR),
            );
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &MagazineWorld) -> Result<(), PassError> {
        let raster = cx.raster()?;
        raster.set_pipeline(self.table.get()?);
        raster.set_bind_group(1, &world.stage.sheets_group, &[]);
        raster.draw(0..TABLE_VERTICES, 0..1);
        raster.set_pipeline(self.sheets.get()?);
        world.stage.bind_sheets(raster);
        draw_runs(raster, world.spans());
        Ok(())
    }
}

#[derive(Debug)]
struct ReflectPass {
    color: TargetId,
    depth: TargetId,
    prepass: RenderPipeline,
    pipeline: RenderPipeline,
    lighting: Option<wgpu::BindGroup>,
}

impl Pass<MagazineWorld> for ReflectPass {
    fn name(&self) -> &'static str {
        "magazine.reflect"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.color, ColorLoad::Clear(wgpu::Color::TRANSPARENT))
            .depth(
                self.depth,
                DepthLoad::Clear(zenith_core::camera::DEPTH_CLEAR),
            );
    }

    fn resize(&mut self, _cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.lighting = None;
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &MagazineWorld) -> Result<(), PassError> {
        if !world.reflect {
            return Ok(());
        }
        let stage = &world.stage;
        let lighting = match &self.lighting {
            Some(group) => group,
            None => self.lighting.insert(stage.lighting_group(
                cx.gpu,
                stage.blank(),
                stage.blank(),
                stage.blank(),
            )),
        };
        let raster = cx.raster()?;
        raster.set_pipeline(self.prepass.get()?);
        stage.bind_sheets(raster);
        draw_runs(raster, world.spans());
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(2, lighting, &[]);
        let prints = &stage.print_groups[..world.sheet_count as usize];
        for (sheet, (prints, span)) in prints.iter().zip(world.spans()).enumerate() {
            raster.set_bind_group(3, prints, &[]);
            let instance = sheet as u32;
            raster.draw_indexed(span.indices(), 0, instance..instance + 1);
        }
        Ok(())
    }
}

#[derive(Debug)]
struct LitPass {
    color: TargetId,
    depth: TargetId,
    mask: TargetId,
    ao: Option<TargetId>,
    reflection: TargetId,
    sheets: RenderPipeline,
    table: RenderPipeline,
    lighting: Option<wgpu::BindGroup>,
}

impl Pass<MagazineWorld> for LitPass {
    fn name(&self) -> &'static str {
        "magazine.lit"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.color, ColorLoad::Clear(wgpu::Color::BLACK))
            .depth_read_only(self.depth)
            .sample(self.mask)
            .sample(self.reflection);
        if let Some(ao) = self.ao {
            io.sample(ao);
        }
    }

    fn resize(&mut self, _cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.lighting = None;
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &MagazineWorld) -> Result<(), PassError> {
        let stage = &world.stage;
        let lighting = match &self.lighting {
            Some(group) => group,
            None => self.lighting.insert(stage.lighting_group(
                cx.gpu,
                cx.targets.view(self.mask),
                self.ao.map_or(stage.blank(), |ao| cx.targets.view(ao)),
                cx.targets.view(self.reflection),
            )),
        };
        let prints = &stage.print_groups[..world.sheet_count as usize];
        let raster = cx.raster()?;
        raster.set_pipeline(self.table.get()?);
        raster.set_bind_group(1, &stage.sheets_group, &[]);
        raster.set_bind_group(2, lighting, &[]);
        raster.set_bind_group(3, &stage.print_groups[0], &[]);
        raster.draw(0..TABLE_VERTICES, 0..1);
        raster.set_pipeline(self.sheets.get()?);
        stage.bind_sheets(raster);
        for (sheet, (group, span)) in prints.iter().zip(world.spans()).enumerate() {
            raster.set_bind_group(3, group, &[]);
            let instance = sheet as u32;
            raster.draw_indexed(span.indices(), 0, instance..instance + 1);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Built {
    pub graph: Graph<MagazineWorld>,
    pub taa: PassHandle<Taa<MagazineWorld>>,
}

fn shadow_depth() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState {
            constant: 2,
            slope_scale: 2.0,
            clamp: 0.0,
        },
    }
}

pub fn build(
    gpu: &Gpu,
    output_format: wgpu::TextureFormat,
    world: &MagazineWorld,
    variant: Variant,
) -> Result<Built, ZenithError> {
    let stage = &world.stage;
    let mut graph = Graph::new(gpu, output_format);
    let depth = graph.transient(TargetDesc::depth("magazine.depth", TargetSize::Render(1.0)));
    let velocity = graph.transient(TargetDesc::new(
        "magazine.velocity",
        SURFACE_VELOCITY_FORMAT,
        TargetSize::Render(1.0),
    ));
    let reflection = graph.transient(TargetDesc::new(
        "magazine.reflection",
        REFLECTION_FORMAT,
        TargetSize::Render(REFLECTION_SCALE),
    ));
    let reflection_depth = graph.transient(TargetDesc::depth(
        "magazine.reflection.depth",
        TargetSize::Render(REFLECTION_SCALE),
    ));
    let color = graph.transient(TargetDesc::new(
        "magazine.color",
        gpu.hdr_format(),
        TargetSize::Render(1.0),
    ));
    let geometry = shader::module(gpu, "magazine.geometry", &GEOMETRY_PARTS);
    let lit = shader::module(gpu, "magazine.lit", &LIT_PARTS);
    let geometry_layout =
        shader::pipeline_layout(gpu, "magazine.geometry", &[&stage.sheets_layout]);
    let lit_layout = shader::pipeline_layout(
        gpu,
        "magazine.lit",
        &[
            &stage.sheets_layout,
            &stage.lighting_layout,
            &stage.print_layout,
        ],
    );
    let spec = |label, layout, module, vertex, fragment, sheets, depth, constants| PipelineSpec {
        label,
        layout,
        module,
        vertex,
        fragment,
        sheets,
        depth,
        constants,
        colors: wgpu::ColorWrites::ALL,
    };
    graph.add_pass(ShadowPass {
        pipeline: pipeline(
            gpu,
            &spec(
                "magazine.shadow",
                &geometry_layout,
                &geometry,
                "vs_shadow",
                None,
                true,
                shadow_depth(),
                &[],
            ),
        ),
    });
    let motion = Some(("fs_motion", SURFACE_VELOCITY_FORMAT));
    graph.add_pass(MotionPass {
        depth,
        velocity,
        sheets: pipeline(
            gpu,
            &spec(
                "magazine.motion",
                &geometry_layout,
                &geometry,
                "vs_motion",
                motion,
                true,
                shader::reverse_z_depth(true),
                &[],
            ),
        ),
        table: pipeline(
            gpu,
            &spec(
                "magazine.motion.table",
                &geometry_layout,
                &geometry,
                "vs_table_motion",
                motion,
                false,
                shader::reverse_z_depth(true),
                &[],
            ),
        ),
    });
    let mask = graph.transient(TargetDesc::new(
        "magazine.mask",
        MASK_FORMAT,
        TargetSize::Render(1.0 / MASK_STEP as f32),
    ));
    graph.add_pass(MaskPass::new(gpu, (mask, depth), stage));
    let ao = variant.ao.then(|| {
        Gtao::add(
            &mut graph,
            gpu,
            AoInputs {
                depth,
                normals: None,
            },
            |world: &MagazineWorld| world.post.ao,
        )
        .ao
    });
    graph.add_pass(ReflectPass {
        color: reflection,
        depth: reflection_depth,
        prepass: pipeline(
            gpu,
            &PipelineSpec {
                colors: wgpu::ColorWrites::empty(),
                ..spec(
                    "magazine.reflect.depth",
                    &geometry_layout,
                    &geometry,
                    "vs_reflected",
                    Some(("fs_reflected_depth", REFLECTION_FORMAT)),
                    true,
                    shader::reverse_z_depth(true),
                    &[],
                )
            },
        ),
        pipeline: pipeline(
            gpu,
            &spec(
                "magazine.reflect",
                &lit_layout,
                &lit,
                "vs_reflected",
                Some(("fs_sheet", REFLECTION_FORMAT)),
                true,
                shader::background_depth(),
                &[("REFLECTED", 1.0)],
            ),
        ),
        lighting: None,
    });
    let hdr = gpu.hdr_format();
    let lit_constants: &[(&str, f64)] = if variant.ao {
        &[]
    } else {
        &[("AMBIENT_OCCLUSION", 0.0)]
    };
    graph.add_pass(LitPass {
        color,
        depth,
        mask,
        ao,
        reflection,
        sheets: pipeline(
            gpu,
            &spec(
                "magazine.lit",
                &lit_layout,
                &lit,
                "vs_surface",
                Some(("fs_sheet", hdr)),
                true,
                shader::background_depth(),
                lit_constants,
            ),
        ),
        table: pipeline(
            gpu,
            &spec(
                "magazine.lit.table",
                &lit_layout,
                &lit,
                "vs_table",
                Some(("fs_table", hdr)),
                false,
                shader::background_depth(),
                lit_constants,
            ),
        ),
        lighting: None,
    });
    let mut stack = PostStack::new(color, |world: &MagazineWorld| world.post.finish)
        .depth(depth)
        .surface_velocity(velocity)
        .taa(|world: &MagazineWorld| world.post.taa)
        .bloom(DEFAULT_BLOOM_LEVELS);
    if variant.dof {
        stack = stack.dof(|world: &MagazineWorld| world.post.dof);
    }
    let post = stack.add(&mut graph, gpu)?;
    let taa = post
        .taa
        .map(|taa| taa.pass)
        .ok_or_else(|| PassError::Failed {
            pass: "magazine.post",
            message: "the post stack was built without temporal anti-aliasing".to_owned(),
        })?;
    Ok(Built { graph, taa })
}
