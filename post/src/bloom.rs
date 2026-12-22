use zenith_core::Gpu;
use zenith_core::graph::{
    ByParity, Graph, Mips, Pass, PassCx, PassError, PassHandle, PassIo, ResizeCx, TargetDesc,
    TargetId, TargetSize,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::shader;
use zenith_core::wgpu;

const SOURCE: &str = include_str!("bloom.wgsl");

#[derive(Clone, Copy, Debug)]
pub struct BloomOutput {
    pub pass: PassHandle<Bloom>,
    pub chain: TargetId,
}

#[derive(Debug)]
pub struct Bloom {
    input: TargetId,
    chain: TargetId,
    layout: wgpu::BindGroupLayout,
    down_karis: RenderPipeline,
    down: RenderPipeline,
    up: RenderPipeline,
    mip_views: Vec<wgpu::TextureView>,
    source: Option<ByParity<wgpu::BindGroup>>,
    down_groups: Vec<wgpu::BindGroup>,
    up_groups: Vec<wgpu::BindGroup>,
}

impl Bloom {
    pub fn add<W: 'static>(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        input: TargetId,
        levels: u32,
    ) -> BloomOutput {
        let format = gpu.hdr_format();
        let chain = graph.transient(
            TargetDesc::new("bloom.chain", format, TargetSize::Render(0.5)).max_mips(levels.max(1)),
        );
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("bloom"),
                entries: &[shader::texture_entry(0, wgpu::ShaderStages::FRAGMENT)],
            });
        let pipeline_layout = shader::pipeline_layout(gpu, "bloom", &[&layout]);
        let module = shader::module(
            gpu,
            "bloom",
            &[shader::GLOBALS, shader::FULLSCREEN, shader::COLOR, SOURCE],
        );
        let pipeline = |entry, blend| {
            shader::fullscreen_pipeline(
                gpu,
                &shader::FullscreenPipeline {
                    label: entry,
                    layout: &pipeline_layout,
                    module: &module,
                    fragment_entry: entry,
                    formats: &[format],
                    blend,
                },
            )
        };
        let bloom = Self {
            input,
            chain,
            down_karis: pipeline("downsample_karis", None),
            down: pipeline("downsample", None),
            up: pipeline("upsample", Some(shader::ADDITIVE)),
            layout,
            mip_views: Vec::new(),
            source: None,
            down_groups: Vec::new(),
            up_groups: Vec::new(),
        };
        BloomOutput {
            pass: graph.add_pass(bloom),
            chain,
        }
    }

    fn source_group(&self, gpu: &Gpu, view: &wgpu::TextureView) -> wgpu::BindGroup {
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bloom.source"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            }],
        })
    }
}

fn attachment(
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> [Option<wgpu::RenderPassColorAttachment<'_>>; 1] {
    [Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load,
            store: wgpu::StoreOp::Store,
        },
    })]
}

impl<W> Pass<W> for Bloom {
    fn name(&self) -> &'static str {
        "bloom"
    }

    fn declare(&self, io: &mut PassIo) {
        io.sample(self.input).encoder_write(
            self.chain,
            Mips::All,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let mips = cx.targets.mip_count(self.chain);
        self.mip_views = (0..mips)
            .map(|mip| cx.mip_view(self.chain, mip).cloned())
            .collect::<Result<_, _>>()?;
        let source =
            cx.by_parity(|targets| Ok(self.source_group(cx.gpu, targets.view(self.input))))?;
        self.source = Some(source);
        self.down_groups = (1..mips as usize)
            .map(|mip| self.source_group(cx.gpu, &self.mip_views[mip - 1]))
            .collect();
        self.up_groups = (1..mips as usize)
            .map(|mip| self.source_group(cx.gpu, &self.mip_views[mip]))
            .collect();
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &W) -> Result<(), PassError> {
        let Some(source) = &self.source else {
            return Err(cx.fail("executed before resize built its bind groups"));
        };
        let source = source.get(cx.targets);
        let (down_karis, down) = (self.down_karis.get()?, self.down.get()?);
        let encoder = cx.encoder()?;
        let groups = std::iter::once(source).chain(&self.down_groups);
        for (mip, (view, group)) in self.mip_views.iter().zip(groups).enumerate() {
            let colors = attachment(view, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
            let mut pass = encoder.render_pass("bloom.down", &colors, None);
            pass.set_pipeline(if mip == 0 { down_karis } else { down });
            pass.set_bind_group(1, group, &[]);
            pass.fullscreen();
        }
        for (view, group) in self.mip_views.iter().zip(&self.up_groups).rev() {
            let colors = attachment(view, wgpu::LoadOp::Load);
            let mut pass = encoder.render_pass("bloom.up", &colors, None);
            pass.set_pipeline(self.up.get()?);
            pass.set_bind_group(1, group, &[]);
            pass.fullscreen();
        }
        Ok(())
    }
}
