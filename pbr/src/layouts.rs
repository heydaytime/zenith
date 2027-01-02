use zenith_core::{Gpu, shader, wgpu};

#[derive(Debug)]
pub struct PbrLayouts {
    pub geometry: wgpu::BindGroupLayout,
    pub material: wgpu::BindGroupLayout,
    pub lighting: wgpu::BindGroupLayout,
    pub cascade: wgpu::BindGroupLayout,
}

fn layout(gpu: &Gpu, label: &str, entries: &[wgpu::BindGroupLayoutEntry]) -> wgpu::BindGroupLayout {
    gpu.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries,
        })
}

pub fn texture_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    sample_type: wgpu::TextureSampleType,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        },
        count: None,
    }
}

pub fn storage_texture_entry(
    binding: u32,
    format: wgpu::TextureFormat,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension,
        },
        count: None,
    }
}

pub fn sampler_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    kind: wgpu::SamplerBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Sampler(kind),
        count: None,
    }
}

impl PbrLayouts {
    pub fn new(gpu: &Gpu) -> Self {
        let vertex = wgpu::ShaderStages::VERTEX;
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let both = vertex | fragment;
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let flat = wgpu::TextureViewDimension::D2;
        let cube = wgpu::TextureViewDimension::Cube;
        Self {
            geometry: layout(
                gpu,
                "pbr.geometry",
                &[
                    shader::storage_entry(0, both, true),
                    shader::storage_entry(1, vertex, true),
                    shader::storage_entry(2, both, true),
                    shader::storage_entry(3, both, true),
                    shader::storage_entry(4, vertex, true),
                    shader::storage_entry(5, vertex, true),
                    shader::storage_entry(6, both, true),
                ],
            ),
            material: layout(
                gpu,
                "pbr.material",
                &[
                    texture_entry(0, fragment, float, flat),
                    texture_entry(1, fragment, float, flat),
                    texture_entry(2, fragment, float, flat),
                    texture_entry(3, fragment, float, flat),
                    texture_entry(4, fragment, float, flat),
                    sampler_entry(5, fragment, wgpu::SamplerBindingType::Filtering),
                ],
            ),
            lighting: layout(
                gpu,
                "pbr.lighting",
                &[
                    shader::uniform_entry(0, fragment),
                    shader::storage_entry(1, fragment, true),
                    shader::storage_entry(2, fragment, true),
                    texture_entry(
                        3,
                        fragment,
                        wgpu::TextureSampleType::Depth,
                        wgpu::TextureViewDimension::D2Array,
                    ),
                    sampler_entry(4, fragment, wgpu::SamplerBindingType::Comparison),
                    texture_entry(5, fragment, float, cube),
                    texture_entry(6, fragment, float, cube),
                    texture_entry(7, fragment, float, flat),
                    shader::storage_entry(8, fragment, true),
                    texture_entry(9, fragment, float, flat),
                    shader::uniform_entry(10, fragment),
                    texture_entry(11, fragment, float, flat),
                ],
            ),
            cascade: layout(gpu, "pbr.cascade", &[shader::uniform_entry(0, vertex)]),
        }
    }
}

pub fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}
