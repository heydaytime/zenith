use zenith_core::pipeline::{ComputePipeline, RenderPipeline};
use zenith_core::{Gpu, shader, wgpu};

use crate::shaders;

#[derive(Clone, Debug)]
pub(crate) struct ResolveLayouts {
    pub accumulation: wgpu::BindGroupLayout,
    pub resolve: wgpu::BindGroupLayout,
    pub resolve_trail: wgpu::BindGroupLayout,
}

#[derive(Debug)]
pub(crate) struct Pipelines {
    pub simulate_params: wgpu::BindGroupLayout,
    pub sprite_params: wgpu::BindGroupLayout,
    pub simulate_page: wgpu::BindGroupLayout,
    pub sprite_page: wgpu::BindGroupLayout,
    pub splat_page: wgpu::BindGroupLayout,
    pub resolve_layouts: ResolveLayouts,
    pub seed: ComputePipeline,
    pub simulate: ComputePipeline,
    pub reset_draw: ComputePipeline,
    pub splat: ComputePipeline,
    pub sprites: RenderPipeline,
    pub resolve: RenderPipeline,
    pub resolve_trail: RenderPipeline,
}

fn layout(gpu: &Gpu, label: &str, entries: &[wgpu::BindGroupLayoutEntry]) -> wgpu::BindGroupLayout {
    gpu.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries,
        })
}

fn page_entries(
    visibility: wgpu::ShaderStages,
    read_only: bool,
) -> [wgpu::BindGroupLayoutEntry; 3] {
    [
        shader::storage_entry(0, visibility, read_only),
        shader::storage_entry(1, visibility, read_only),
        shader::uniform_entry(2, visibility),
    ]
}

fn sprite_page_entries() -> [wgpu::BindGroupLayoutEntry; 4] {
    let vertex = wgpu::ShaderStages::VERTEX;
    let [positions, velocities, page] = page_entries(vertex, true);
    [
        positions,
        velocities,
        page,
        shader::storage_entry(3, vertex, true),
    ]
}

fn splat_page_entries() -> [wgpu::BindGroupLayoutEntry; 5] {
    let compute = wgpu::ShaderStages::COMPUTE;
    let [positions, velocities, page] = page_entries(compute, true);
    [
        positions,
        velocities,
        page,
        shader::storage_entry(3, compute, false),
        shader::storage_entry(4, compute, false),
    ]
}

fn accumulation_entries(visibility: wgpu::ShaderStages) -> [wgpu::BindGroupLayoutEntry; 2] {
    [
        shader::storage_entry(0, visibility, false),
        shader::uniform_entry(1, visibility),
    ]
}

fn unfilterable_texture(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn compute(
    gpu: &Gpu,
    label: &str,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
) -> ComputePipeline {
    gpu.compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        module,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    })
}

fn resolve_pipeline(
    gpu: &Gpu,
    label: &str,
    group: &wgpu::BindGroupLayout,
    parts: &[&str],
    entry: &str,
    format: wgpu::TextureFormat,
) -> RenderPipeline {
    let pipeline_layout = shader::pipeline_layout(gpu, label, &[group]);
    let module = shader::module(gpu, label, parts);
    shader::mesh_pipeline(
        gpu,
        &shader::MeshPipeline {
            label,
            layout: &pipeline_layout,
            module: &module,
            vertex_entry: "fx_resolve_vs",
            fragment_entry: entry,
            buffers: &[],
            format,
            samples: 1,
            depth: None,
            cull: None,
            blend: Some(shader::ADDITIVE),
        },
    )
}

impl Pipelines {
    pub fn new(gpu: &Gpu, shapes: &str, format: wgpu::TextureFormat) -> Self {
        let compute_stage = wgpu::ShaderStages::COMPUTE;
        let drawing = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::COMPUTE;
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let simulate_params = layout(
            gpu,
            "fx.simulate.params",
            &[shader::uniform_entry(0, compute_stage)],
        );
        let sprite_params = layout(
            gpu,
            "fx.sprite.params",
            &[shader::uniform_entry(0, drawing)],
        );
        let simulate_page = layout(gpu, "fx.simulate.page", &page_entries(compute_stage, false));
        let sprite_page = layout(gpu, "fx.sprite.page", &sprite_page_entries());
        let splat_page = layout(gpu, "fx.splat.page", &splat_page_entries());
        let accumulation = layout(gpu, "fx.splat", &accumulation_entries(compute_stage));
        let resolve = layout(gpu, "fx.resolve", &accumulation_entries(fragment));
        let [storage, params] = accumulation_entries(fragment);
        let resolve_trail = layout(
            gpu,
            "fx.resolve.trail",
            &[storage, params, unfilterable_texture(2)],
        );
        let simulate_layout =
            shader::pipeline_layout(gpu, "fx.simulate", &[&simulate_params, &simulate_page]);
        let simulate_module =
            shader::module(gpu, "fx.simulate", &shaders::simulation_parts(shapes));
        let splat_layout = shader::pipeline_layout(
            gpu,
            "fx.splat",
            &[&sprite_params, &splat_page, &accumulation],
        );
        let splat_module = shader::module(gpu, "fx.splat", &shaders::SPLAT_PARTS);
        let sprite_layout =
            shader::pipeline_layout(gpu, "fx.sprites", &[&sprite_params, &sprite_page]);
        let sprite_module = shader::module(gpu, "fx.sprites", &shaders::SPRITE_PARTS);
        let sprites = shader::mesh_pipeline(
            gpu,
            &shader::MeshPipeline {
                label: "fx.sprites",
                layout: &sprite_layout,
                module: &sprite_module,
                vertex_entry: "fx_sprite_vs",
                fragment_entry: "fx_sprite_fs",
                buffers: &[],
                format,
                samples: 1,
                depth: None,
                cull: None,
                blend: Some(shader::ADDITIVE),
            },
        );
        Self {
            seed: compute(
                gpu,
                "fx.seed",
                &simulate_layout,
                &simulate_module,
                "fx_seed",
            ),
            simulate: compute(
                gpu,
                "fx.simulate",
                &simulate_layout,
                &simulate_module,
                "fx_simulate",
            ),
            splat: compute(gpu, "fx.splat", &splat_layout, &splat_module, "fx_splat"),
            reset_draw: compute(
                gpu,
                "fx.reset_draw",
                &splat_layout,
                &splat_module,
                "fx_reset_draw",
            ),
            resolve: resolve_pipeline(
                gpu,
                "fx.resolve",
                &resolve,
                &shaders::RESOLVE_PARTS,
                "fx_resolve_fs",
                format,
            ),
            resolve_trail: resolve_pipeline(
                gpu,
                "fx.resolve.trail",
                &resolve_trail,
                &shaders::RESOLVE_TRAIL_PARTS,
                "fx_resolve_trail_fs",
                format,
            ),
            sprites,
            simulate_params,
            sprite_params,
            simulate_page,
            sprite_page,
            splat_page,
            resolve_layouts: ResolveLayouts {
                accumulation,
                resolve,
                resolve_trail,
            },
        }
    }
}
