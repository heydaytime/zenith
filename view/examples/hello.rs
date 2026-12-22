use zenith_core::camera::{Camera, CameraHistory};
use zenith_core::graph::{ColorLoad, Graph, Pass, PassCx, PassError, PassIo};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::scene::{RenderCx, Scene, SceneInit, UpdateCx};
use zenith_core::{ZenithError, shader, wgpu};
use zenith_view::ViewError;

const DAWN: &str = "
@fragment
fn dawn(in: FullscreenOut) -> @location(0) vec4f {
    let drift = 0.04 * sin(frame.time.x * 0.5 + in.uv.x * 3.0);
    let height = clamp(1.0 - in.uv.y + drift, 0.0, 1.0);
    let ground = vec3f(0.98, 0.72, 0.50);
    let sky = vec3f(0.24, 0.42, 0.66);
    return vec4f(mix(ground, sky, smoothstep(0.05, 0.95, height)), 1.0);
}
";

struct DawnPass {
    pipeline: RenderPipeline,
}

impl DawnPass {
    fn new(init: &SceneInit<'_>) -> Self {
        let layout = shader::pipeline_layout(init.gpu, "dawn", &[]);
        let module = shader::module(
            init.gpu,
            "dawn",
            &[shader::GLOBALS, shader::FULLSCREEN, DAWN],
        );
        Self {
            pipeline: shader::fullscreen_pipeline(
                init.gpu,
                &shader::FullscreenPipeline {
                    label: "dawn",
                    layout: &layout,
                    module: &module,
                    fragment_entry: "dawn",
                    formats: &[init.output_format],
                    blend: None,
                },
            ),
        }
    }
}

impl Pass<()> for DawnPass {
    fn name(&self) -> &'static str {
        "dawn"
    }

    fn declare(&self, io: &mut PassIo) {
        io.output(ColorLoad::Clear(wgpu::Color::BLACK));
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &()) -> Result<(), PassError> {
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.fullscreen();
        Ok(())
    }
}

struct Hello {
    graph: Graph<()>,
    camera: Camera,
    history: CameraHistory,
}

impl Hello {
    fn new(init: &SceneInit<'_>) -> Self {
        let mut graph = Graph::new(init.gpu, init.output_format);
        graph.add_pass(DawnPass::new(init));
        Self {
            graph,
            camera: Camera::default(),
            history: CameraHistory::default(),
        }
    }
}

impl Scene for Hello {
    fn name(&self) -> &'static str {
        "hello"
    }

    fn update(&mut self, _cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        let (time, scale) = (cx.time, cx.render_scale);
        self.graph.render(cx, &(), |extent| {
            self.history.uniform(&self.camera, extent, time, scale)
        })?;
        Ok(())
    }
}

fn main() -> Result<(), ViewError> {
    zenith_view::show("hello", |init| Ok(Hello::new(init)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use zenith_headless::{Headless, RenderSpec, Tolerance, assert_golden};

    #[test]
    fn hello_matches_its_picture() -> Result<(), Box<dyn std::error::Error>> {
        let mut headless = Headless::new()?;
        let mut scene = Hello::new(&headless.init());
        let rendered = headless.render(&mut scene, &RenderSpec::new(640, 360, 2, 1.0 / 60.0))?;
        let pictures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
        assert_golden(&pictures, "hello", &rendered.image, Tolerance::default())?;
        Ok(())
    }
}
