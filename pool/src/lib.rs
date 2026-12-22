use zenith_core::camera::{Camera, CameraHistory};
use zenith_core::glam::Vec2;
use zenith_core::graph::{
    ByParity, ColorLoad, Graph, Pass, PassCx, PassError, PassIo, ResizeCx, TargetDesc, TargetId,
    TargetSize,
};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::scene::{RenderCx, Scene, SceneInit, UpdateCx};
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::{ZenithError, shader, wgpu};

const PARTS: [&str; 4] = [
    shader::GLOBALS,
    shader::FULLSCREEN,
    shader::MATH,
    include_str!("pool.wgsl"),
];
const GRID: TargetSize = TargetSize::Fixed(256, 144);
const HEIGHT_AND_SPEED: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const RAIN_SECONDS: f64 = 1.4;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Touch {
    at: [f32; 2],
    radius: f32,
    push: f32,
}

#[derive(Debug)]
struct WaterPass {
    name: &'static str,
    read: TargetId,
    write: Option<TargetId>,
    pipeline: RenderPipeline,
    layout: wgpu::BindGroupLayout,
    touch: TrackedBuffer,
    groups: Option<ByParity<wgpu::BindGroup>>,
}

impl WaterPass {
    fn new(
        init: &SceneInit<'_>,
        name: &'static str,
        read: TargetId,
        write: Option<TargetId>,
    ) -> Self {
        let gpu = init.gpu;
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(name),
                entries: &[
                    shader::texture_entry(0, wgpu::ShaderStages::FRAGMENT),
                    shader::uniform_entry(1, wgpu::ShaderStages::FRAGMENT),
                ],
            });
        let pipeline = shader::fullscreen_pipeline(
            gpu,
            &shader::FullscreenPipeline {
                label: name,
                layout: &shader::pipeline_layout(gpu, name, &[&layout]),
                module: &shader::module(gpu, name, &PARTS),
                fragment_entry: name,
                formats: &[write.map_or(init.output_format, |_| HEIGHT_AND_SPEED)],
                blend: None,
            },
        );
        Self {
            name,
            read,
            write,
            pipeline,
            layout,
            touch: gpu.uniform_buffer::<Touch>(name),
            groups: None,
        }
    }
}

impl Pass<Touch> for WaterPass {
    fn name(&self) -> &'static str {
        self.name
    }

    fn declare(&self, io: &mut PassIo) {
        let clear = ColorLoad::Clear(wgpu::Color::BLACK);
        match self.write {
            Some(target) => io.color(target, clear),
            None => io.output(clear),
        }
        .sample(self.read);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.groups = Some(cx.by_parity(|targets| {
            Ok(cx.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(self.name),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(targets.view(self.read)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.touch.as_entire_binding(),
                    },
                ],
            }))
        })?);
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, touch: &Touch) -> Result<(), PassError> {
        cx.gpu
            .queue
            .write_buffer(&self.touch, 0, bytemuck::bytes_of(touch));
        let Some(groups) = &self.groups else {
            return Err(cx.fail("drawn before it was given a size"));
        };
        let group = groups.get(cx.targets);
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.set_bind_group(1, group, &[]);
        raster.fullscreen();
        Ok(())
    }
}

#[derive(Debug)]
pub struct PoolScene {
    graph: Graph<Touch>,
    touch: Touch,
    rain: f64,
    next_drop: f64,
    drops: u32,
    camera: Camera,
    history: CameraHistory,
}

impl PoolScene {
    pub const NAME: &'static str = "pool";

    pub fn new(init: &SceneInit<'_>) -> Self {
        let mut graph = Graph::new(init.gpu, init.output_format);
        let water = graph.history(TargetDesc::new("water", HEIGHT_AND_SPEED, GRID));
        graph.add_pass(WaterPass::new(
            init,
            "move_water",
            water.previous,
            Some(water.current),
        ));
        graph.add_pass(WaterPass::new(init, "light_pool", water.current, None));
        Self {
            graph,
            touch: Touch::default(),
            rain: RAIN_SECONDS,
            next_drop: 0.0,
            drops: 0,
            camera: Camera::default(),
            history: CameraHistory::default(),
        }
    }

    fn raindrop(&mut self, seconds: f64) -> Touch {
        self.next_drop = seconds + self.rain;
        self.drops += 1;
        let step = self.drops as f32;
        Touch {
            at: [(step * 0.618).fract(), (step * 0.414).fract()],
            radius: 0.035,
            push: 0.5,
        }
    }
}

impl Scene for PoolScene {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        let finger = cx
            .input
            .active_pointers()
            .next()
            .map(|pointer| pointer.position);
        let due = self.rain > 0.0 && cx.time.seconds >= self.next_drop;
        self.touch = match finger {
            Some(position) => Touch {
                at: (position / cx.output_extent.as_vec2().max(Vec2::ONE)).to_array(),
                radius: 0.03,
                push: 0.12,
            },
            None if due => self.raindrop(cx.time.seconds),
            None => Touch::default(),
        };
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        let (time, scale) = (cx.time, cx.render_scale);
        self.graph.render(cx, &self.touch, |extent| {
            self.history.uniform(&self.camera, extent, time, scale)
        })?;
        Ok(())
    }

    fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
        match (command, arguments) {
            ("rain", [seconds]) if *seconds >= 0.0 => {
                self.rain = f64::from(*seconds);
                Ok(())
            }
            ("rain", _) => Err(ZenithError::BadCommand {
                command: command.to_owned(),
                expected: "the seconds between drops, or 0 for none",
            }),
            _ => Err(ZenithError::UnknownCommand {
                scene: Self::NAME,
                command: command.to_owned(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_shader_is_valid_wgsl() {
        shader::check_wgsl("pool", &PARTS).unwrap();
    }
}
