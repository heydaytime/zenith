use zenith_core::Gpu;
use zenith_core::graph::{TargetSize, Targets};
use zenith_core::pipeline::{ComputePipeline, RenderPipeline};
use zenith_core::shader;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::wgpu;

pub type Getter<W, S> = fn(&W) -> S;

pub const LDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgb10a2Unorm;
pub const HISTORY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Render,
    Output,
}

impl Resolution {
    pub fn size(self, scale: f32) -> TargetSize {
        match self {
            Self::Render => TargetSize::Render(scale),
            Self::Output => TargetSize::Output(scale),
        }
    }
}

pub(crate) const FRAGMENT: wgpu::ShaderStages = wgpu::ShaderStages::FRAGMENT;
pub(crate) const COMPUTE: wgpu::ShaderStages = wgpu::ShaderStages::COMPUTE;

pub(crate) fn depth_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub(crate) fn exact_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub(crate) fn texture_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    shader::texture_entry(binding, visibility)
}

pub(crate) fn uniform_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    shader::uniform_entry(binding, visibility)
}

pub(crate) fn layout(
    gpu: &Gpu,
    label: &str,
    entries: &[wgpu::BindGroupLayoutEntry],
) -> wgpu::BindGroupLayout {
    gpu.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries,
        })
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Bind<'a> {
    View(&'a wgpu::TextureView),
    Buffer(&'a wgpu::Buffer),
}

pub(crate) fn group(
    gpu: &Gpu,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    resources: &[Bind<'_>],
) -> wgpu::BindGroup {
    let numbered: Vec<(u32, Bind<'_>)> = resources
        .iter()
        .enumerate()
        .map(|(binding, resource)| (binding as u32, *resource))
        .collect();
    group_at(gpu, label, layout, &numbered)
}

pub(crate) fn group_at(
    gpu: &Gpu,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    resources: &[(u32, Bind<'_>)],
) -> wgpu::BindGroup {
    let entries: Vec<wgpu::BindGroupEntry<'_>> = resources
        .iter()
        .map(|(binding, resource)| wgpu::BindGroupEntry {
            binding: *binding,
            resource: match resource {
                Bind::View(view) => wgpu::BindingResource::TextureView(view),
                Bind::Buffer(buffer) => buffer.as_entire_binding(),
            },
        })
        .collect();
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &entries,
    })
}

pub(crate) fn module(gpu: &Gpu, label: &str, parts: &[&str]) -> wgpu::ShaderModule {
    shader::module(gpu, label, parts)
}

pub(crate) fn fullscreen(
    gpu: &Gpu,
    label: &str,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
    formats: &[wgpu::TextureFormat],
) -> RenderPipeline {
    shader::fullscreen_pipeline(
        gpu,
        &shader::FullscreenPipeline {
            label,
            layout,
            module,
            fragment_entry: entry,
            formats,
            blend: None,
        },
    )
}

pub(crate) fn compute(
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

pub(crate) fn uniform<T: bytemuck::Pod>(gpu: &Gpu, label: &str) -> TrackedBuffer {
    gpu.uniform_buffer::<T>(label)
}

pub(crate) fn write<T: bytemuck::Pod>(gpu: &Gpu, buffer: &wgpu::Buffer, value: &T) {
    gpu.queue.write_buffer(buffer, 0, bytemuck::bytes_of(value));
}

pub(crate) fn extent_of(targets: &Targets, id: zenith_core::graph::TargetId) -> [f32; 2] {
    let extent = targets.extent(id);
    [extent.x as f32, extent.y as f32]
}
