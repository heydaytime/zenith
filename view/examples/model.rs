use std::f32::consts::FRAC_PI_4;
use std::io::Write;
use std::process::ExitCode;

use zenith_core::ZenithError;
use zenith_core::camera::{Camera, CameraHistory, OrbitController, OrbitPose};
use zenith_core::glam::{Affine3A, Vec3};
use zenith_core::graph::Graph;
use zenith_core::scene::{RenderCx, Scene, SceneInit, UpdateCx};
use zenith_gltf::{Model, ModelLoad};
use zenith_pbr::hdr::HdrImage;
use zenith_pbr::{PbrConfig, PbrScene, add_passes};
use zenith_post::{FinishSettings, PostStack, TaaSettings, jitter};
use zenith_view::ViewError;

const VIEW: OrbitPose = OrbitPose {
    target: Vec3::ZERO,
    distance: 3.2,
    yaw: FRAC_PI_4,
    pitch: 0.25,
};

struct Viewer {
    graph: Graph<PbrScene>,
    pbr: PbrScene,
    load: ModelLoad,
    model: Option<Model>,
    camera: Camera,
    orbit: OrbitController,
    history: CameraHistory,
}

fn overcast(direction: Vec3) -> Vec3 {
    let lamp = direction.dot(Vec3::new(-0.6, 0.7, 0.4)).max(0.0).powi(24);
    Vec3::splat(0.35 + 0.45 * direction.y.max(-0.5)) + Vec3::splat(9.0 * lamp)
}

impl Viewer {
    fn new(init: &mut SceneInit<'_>, path: &str) -> Result<Self, ZenithError> {
        let mut pbr = PbrScene::new(init.gpu, PbrConfig::default());
        pbr.set_environment(init.gpu, &HdrImage::paint(256, 128, overcast));
        pbr.environment.sky_blur = 1.0;
        let mut graph = Graph::new(init.gpu, init.output_format);
        let (passes, _) = add_passes(&mut graph, init.gpu, &pbr, None, false);
        PostStack::new(passes.output, |_: &PbrScene| FinishSettings::default())
            .depth(passes.targets.depth)
            .velocity(passes.targets.velocity)
            .taa(|_: &PbrScene| TaaSettings::default())
            .add(&mut graph, init.gpu)?;
        Ok(Self {
            graph,
            pbr,
            load: ModelLoad::start(init.assets, path),
            model: None,
            camera: Camera::default(),
            orbit: OrbitController::new(VIEW),
            history: CameraHistory::default(),
        })
    }
}

impl Scene for Viewer {
    fn name(&self) -> &'static str {
        "model"
    }

    fn ready(&self) -> bool {
        self.model.is_some()
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        if let Some(model) = self.load.poll(cx.gpu, cx.assets, &mut self.pbr)? {
            let fit = Affine3A::from_scale(Vec3::splat(1.0 / model.bounds.radius))
                * Affine3A::from_translation(-model.bounds.center);
            model.spawn(&mut self.pbr, fit, 0, true)?;
            self.model = Some(model);
        }
        if let Some(model) = &self.model {
            model.check(cx.assets)?;
        }
        self.orbit.update(cx.input, cx.time.dt);
        self.orbit.apply(&mut self.camera);
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        let (time, scale) = (cx.time, cx.render_scale);
        self.camera.jitter_px = jitter(time.index, scale);
        self.pbr
            .prepare(cx.gpu, cx.assets, &self.camera, cx.output.extent)?;
        let (camera, history) = (&self.camera, &mut self.history);
        self.graph.render(cx, &self.pbr, |extent| {
            history.uniform(camera, extent, time, scale)
        })?;
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
enum ModelError {
    #[error("usage: model FILE.glb")]
    Usage,
    #[error(transparent)]
    File(#[from] std::io::Error),
    #[error(transparent)]
    View(#[from] ViewError),
}

fn open() -> Result<(), ModelError> {
    let file = std::env::args().nth(1).ok_or(ModelError::Usage)?;
    let path = std::fs::canonicalize(file)?.to_string_lossy().into_owned();
    zenith_view::show("model", |init| Viewer::new(init, &path))?;
    Ok(())
}

fn main() -> ExitCode {
    match open() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ignored = writeln!(std::io::stderr(), "model: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_headless::{Headless, RenderSpec};

    #[test]
    fn a_model_opens_in_the_middle_of_the_picture() -> Result<(), Box<dyn std::error::Error>> {
        let mut headless = Headless::new()?;
        let mut scene = Viewer::new(&mut headless.init(), "cache/models/DamagedHelmet.glb")?;
        let rendered = headless.render(&mut scene, &RenderSpec::new(640, 360, 30, 1.0 / 60.0))?;
        assert!(scene.ready());
        assert_ne!(rendered.image.pixel(320, 180), rendered.image.pixel(10, 10));
        Ok(())
    }
}
