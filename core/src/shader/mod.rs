use crate::Gpu;
use crate::pipeline::RenderPipeline;

pub const GLOBALS: &str = include_str!("globals.wgsl");
pub const FULLSCREEN: &str = include_str!("fullscreen.wgsl");
pub const COLOR: &str = include_str!("color.wgsl");
pub const MATH: &str = include_str!("math.wgsl");

pub const FULLSCREEN_ENTRY: &str = "fullscreen_vs";

pub const ADDITIVE: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

pub fn compose(parts: &[&str]) -> String {
    let mut source = String::with_capacity(parts.iter().map(|part| part.len() + 1).sum());
    for part in parts {
        source.push_str(part);
        source.push('\n');
    }
    source
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("WGSL module `{label}` is invalid:\n{report}")]
pub struct WgslError {
    pub label: String,
    pub report: String,
}

#[cfg(not(target_arch = "wasm32"))]
pub fn check_wgsl(label: &str, parts: &[&str]) -> Result<(), WgslError> {
    check(label, parts, naga::valid::Capabilities::default())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn check_traced(label: &str, parts: &[&str]) -> Result<(), WgslError> {
    check(
        label,
        parts,
        naga::valid::Capabilities::default()
            | naga::valid::Capabilities::RAY_QUERY
            | naga::valid::Capabilities::TEXTURE_AND_SAMPLER_BINDING_ARRAY
            | naga::valid::Capabilities::TEXTURE_AND_SAMPLER_BINDING_ARRAY_NON_UNIFORM_INDEXING,
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn check(
    label: &str,
    parts: &[&str],
    capabilities: naga::valid::Capabilities,
) -> Result<(), WgslError> {
    let source = compose(parts);
    let error = |report| WgslError {
        label: label.to_owned(),
        report,
    };
    let module = naga::front::wgsl::parse_str(&source)
        .map_err(|parse| error(parse.emit_to_string_with_path(&source, label)))?;
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), capabilities)
        .validate(&module)
        .map_err(|invalid| error(invalid.emit_to_string_with_path(&source, label)))?;
    let functions = module
        .functions
        .iter()
        .map(|(handle, function)| (function, &info[handle]));
    let entries = module
        .entry_points
        .iter()
        .enumerate()
        .map(|(index, entry)| (&entry.function, info.get_entry_point(index)));
    match functions
        .chain(entries)
        .find_map(|(function, info)| scrambled_copy(&module, function, info))
    {
        Some(name) => Err(error(format!(
            "a whole `{name}` is copied out of storage and passed on, which Adreno graphics chips scramble. \
             Return it from a function that reads each member: `{name}(items[i].first, items[i].second)`"
        ))),
        None => Ok(()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn scrambled_copy<'a>(
    module: &'a naga::Module,
    function: &naga::Function,
    info: &naga::valid::FunctionInfo,
) -> Option<&'a str> {
    let expressions = &function.expressions;
    expressions.iter().find_map(|(copy, expression)| {
        let naga::Expression::Load { pointer } = expression else {
            return None;
        };
        let naga::TypeInner::Pointer {
            base,
            space: naga::AddressSpace::Storage { .. },
        } = *info[*pointer].ty.inner_with(&module.types)
        else {
            return None;
        };
        let naga::TypeInner::Struct { members, .. } = &module.types[base].inner else {
            return None;
        };
        let mixed = members.len() > 1
            && members.iter().any(|member| {
                matches!(
                    module.types[member.ty].inner,
                    naga::TypeInner::Vector {
                        size: naga::VectorSize::Tri,
                        ..
                    }
                )
            });
        let member_reads = expressions
            .iter()
            .filter(|(_, reader)| {
                matches!(reader, naga::Expression::AccessIndex { base, .. } if *base == copy)
            })
            .count();
        (mixed && info[copy].ref_count > member_reads)
            .then(|| module.types[base].name.as_deref().unwrap_or("struct"))
    })
}

pub fn module(gpu: &Gpu, label: &str, parts: &[&str]) -> wgpu::ShaderModule {
    gpu.device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(compose(parts).into()),
        })
}

pub fn pipeline_layout(
    gpu: &Gpu,
    label: &str,
    groups: &[&wgpu::BindGroupLayout],
) -> wgpu::PipelineLayout {
    let mut layouts: Vec<Option<&wgpu::BindGroupLayout>> = Vec::with_capacity(groups.len() + 1);
    layouts.push(Some(&gpu.globals_layout));
    layouts.extend(groups.iter().copied().map(Some));
    gpu.device
        .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &layouts,
            immediate_size: 0,
        })
}

pub fn texture_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub fn storage_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    read_only: bool,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FullscreenPipeline<'a> {
    pub label: &'a str,
    pub layout: &'a wgpu::PipelineLayout,
    pub module: &'a wgpu::ShaderModule,
    pub fragment_entry: &'a str,
    pub formats: &'a [wgpu::TextureFormat],
    pub blend: Option<wgpu::BlendState>,
}

pub fn fullscreen_pipeline(gpu: &Gpu, spec: &FullscreenPipeline<'_>) -> RenderPipeline {
    switched_pipeline(gpu, spec, &[])
}

pub fn switched_pipeline(
    gpu: &Gpu,
    spec: &FullscreenPipeline<'_>,
    constants: &[(&str, f64)],
) -> RenderPipeline {
    let targets: Vec<Option<wgpu::ColorTargetState>> = spec
        .formats
        .iter()
        .map(|format| {
            Some(wgpu::ColorTargetState {
                format: *format,
                blend: spec.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })
        })
        .collect();
    gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(spec.label),
        layout: Some(spec.layout),
        vertex: wgpu::VertexState {
            module: spec.module,
            entry_point: Some(FULLSCREEN_ENTRY),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: spec.module,
            entry_point: Some(spec.fragment_entry),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants,
                ..Default::default()
            },
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[derive(Clone, Debug)]
pub struct MeshPipeline<'a> {
    pub label: &'a str,
    pub layout: &'a wgpu::PipelineLayout,
    pub module: &'a wgpu::ShaderModule,
    pub vertex_entry: &'a str,
    pub fragment_entry: &'a str,
    pub buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    pub format: wgpu::TextureFormat,
    pub samples: u32,
    pub depth: Option<wgpu::DepthStencilState>,
    pub cull: Option<wgpu::Face>,
    pub blend: Option<wgpu::BlendState>,
}

pub fn mesh_pipeline(gpu: &Gpu, spec: &MeshPipeline<'_>) -> RenderPipeline {
    gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(spec.label),
        layout: Some(spec.layout),
        vertex: wgpu::VertexState {
            module: spec.module,
            entry_point: Some(spec.vertex_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: spec.buffers,
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: spec.cull,
            ..Default::default()
        },
        depth_stencil: spec.depth.clone(),
        multisample: wgpu::MultisampleState {
            count: spec.samples,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: spec.module,
            entry_point: Some(spec.fragment_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: spec.format,
                blend: spec.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

pub fn background_depth() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
        ..reverse_z_depth(false)
    }
}

pub fn reverse_z_depth(write: bool) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: crate::camera::DEPTH_FORMAT,
        depth_write_enabled: Some(write),
        depth_compare: Some(wgpu::CompareFunction::Greater),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_chunks_compose_into_valid_wgsl() {
        check_wgsl("chunks", &[GLOBALS, FULLSCREEN, COLOR, MATH]).unwrap();
    }

    const ITEMS: &str = "
struct Item { center: vec3f, kind: u32 }
@group(0) @binding(0) var<storage, read> items: array<Item>;
fn kind_of(item: Item) -> u32 { return item.kind; }";

    #[test]
    fn a_struct_copied_whole_from_storage_may_not_be_passed_on() {
        let whole = "fn f(i: u32) -> u32 { let item = items[i]; return kind_of(item); }";
        let error = check_wgsl("whole", &[ITEMS, whole]).unwrap_err();
        assert!(error.report.contains("a whole `Item`"), "{error}");
        let members = "fn f(i: u32) -> u32 { let item = items[i]; return item.kind; }";
        check_wgsl("members", &[ITEMS, members]).unwrap();
        let built = "fn f(i: u32) -> u32 { return kind_of(Item(items[i].center, items[i].kind)); }";
        check_wgsl("built", &[ITEMS, built]).unwrap();
    }

    #[test]
    fn invalid_wgsl_reports_the_label() {
        let error = check_wgsl("broken", &["fn f() -> f32 { return vec2f(1.0); }"]).unwrap_err();
        assert_eq!(error.label, "broken");
        assert!(error.report.contains("broken"));
    }
}
