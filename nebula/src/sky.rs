use zenith_core::graph::{
    ColorLoad, Graph, History, Pass, PassCx, PassError, PassIo, ResizeCx, TargetDesc, TargetId,
    TargetSize, Targets,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::{Gpu, shader, wgpu};

use crate::NebulaWorld;

pub const SOURCE: &str = include_str!("sky.wgsl");
pub const PARTS: [&str; 5] = [
    shader::GLOBALS,
    shader::FULLSCREEN,
    shader::MATH,
    shader::COLOR,
    SOURCE,
];

const HAZE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SkyUniform {
    pub stars: [f32; 4],
    pub light: [f32; 4],
    pub flash: [f32; 4],
}

impl SkyUniform {
    pub fn new(brightness: f32, density: f32) -> Self {
        Self {
            stars: [brightness, density, 0.0, 0.0],
            light: [0.55, 0.0, 0.0, 0.0],
            flash: [0.0; 4],
        }
    }

    pub fn set_stretch(&mut self, stretch: f32) {
        self.light[0] = stretch;
    }
}

fn views(targets: &Targets, history: History) -> [&wgpu::TextureView; 2] {
    [
        targets.view(history.current),
        targets.view(history.previous),
    ]
}

fn filtered_layout(gpu: &Gpu, label: &str, count: u32) -> wgpu::BindGroupLayout {
    let fragment = wgpu::ShaderStages::FRAGMENT;
    let entries: Vec<wgpu::BindGroupLayoutEntry> = (0..count)
        .map(|binding| shader::texture_entry(binding, fragment))
        .chain(std::iter::once(shader::uniform_entry(count, fragment)))
        .collect();
    gpu.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &entries,
        })
}

fn pipeline(
    gpu: &Gpu,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    parts: &[&str],
    entry: &str,
    format: wgpu::TextureFormat,
) -> RenderPipeline {
    let pipeline_layout = shader::pipeline_layout(gpu, label, &[layout]);
    let module = shader::module(gpu, label, parts);
    shader::fullscreen_pipeline(
        gpu,
        &shader::FullscreenPipeline {
            label,
            layout: &pipeline_layout,
            module: &module,
            fragment_entry: entry,
            formats: &[format],
            blend: None,
        },
    )
}

fn group(
    gpu: &Gpu,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    views: &[&wgpu::TextureView],
    params: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let entries: Vec<wgpu::BindGroupEntry<'_>> = views
        .iter()
        .zip(0..)
        .map(|(view, binding)| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        })
        .chain(std::iter::once(wgpu::BindGroupEntry {
            binding: views.len() as u32,
            resource: params.as_entire_binding(),
        }))
        .collect();
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &entries,
    })
}

pub const HAZE_LEVELS: usize = 3;

#[derive(Debug)]
pub struct SkyPass {
    particles: History,
    haze: [History; HAZE_LEVELS],
    hdr: TargetId,
    layout: wgpu::BindGroupLayout,
    pipeline: RenderPipeline,
    params: TrackedBuffer,
    groups: Option<[wgpu::BindGroup; 2]>,
}

pub fn haze_targets(graph: &mut Graph<NebulaWorld>) -> [History; HAZE_LEVELS] {
    [0.5, 0.25, 0.125].map(|scale| {
        graph.history(TargetDesc::new(
            "nebula.haze",
            HAZE_FORMAT,
            TargetSize::Render(scale),
        ))
    })
}

pub fn add_pass(
    graph: &mut Graph<NebulaWorld>,
    gpu: &Gpu,
    particles: History,
    haze: [History; HAZE_LEVELS],
    hdr: TargetId,
) {
    let layout = filtered_layout(gpu, "nebula.sky", 1 + HAZE_LEVELS as u32);
    let pipeline = pipeline(
        gpu,
        "nebula.sky",
        &layout,
        &PARTS,
        "nebula_sky",
        gpu.hdr_format(),
    );
    graph.add_pass(SkyPass {
        particles,
        haze,
        hdr,
        layout,
        pipeline,
        params: gpu.uniform_buffer::<SkyUniform>("nebula.sky"),
        groups: None,
    });
}

impl Pass<NebulaWorld> for SkyPass {
    fn name(&self) -> &'static str {
        "nebula.sky"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color(self.hdr, ColorLoad::Clear(wgpu::Color::BLACK))
            .sample(self.particles.current);
        for level in &self.haze {
            io.sample(level.current);
        }
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.groups = Some([0, 1].map(|parity| {
            let views: [&wgpu::TextureView; 1 + HAZE_LEVELS] = [
                views(cx.targets, self.particles)[parity],
                views(cx.targets, self.haze[0])[parity],
                views(cx.targets, self.haze[1])[parity],
                views(cx.targets, self.haze[2])[parity],
            ];
            group(cx.gpu, "nebula.sky", &self.layout, &views, &self.params)
        }));
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &NebulaWorld) -> Result<(), PassError> {
        let Some(groups) = &self.groups else {
            return Err(cx.fail("executed before resize built its bind groups"));
        };
        let group = &groups[cx.targets.history_parity()];
        cx.gpu
            .queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&world.sky));
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.fullscreen();
        Ok(())
    }
}
