mod glaze;
mod lathe;
mod table;

use zenith_core::ZenithError;
use zenith_core::camera::{Camera, CameraHistory, OrbitController, OrbitPose};
use zenith_core::glam::Vec3;
use zenith_core::graph::{Graph, PassHandle};
use zenith_core::scene::{RenderCx, Scene, SceneInit, UpdateCx};
use zenith_pbr::passes::IblPass;
use zenith_pbr::{PbrConfig, PbrError, PbrScene, PbrWorld, Sun, add_passes};
use zenith_post::{
    AoSettings, DofSettings, FinishSettings, GradeSettings, LensSettings, PostStack, TaaSettings,
    Tonemapper,
};

use glaze::Speckle;

const FIRST_LOOK: OrbitPose = OrbitPose {
    target: Vec3::new(0.15, 1.62, -0.3),
    distance: 14.5,
    yaw: 0.10,
    pitch: 0.16,
};
const YAW: f32 = 1.0;
const PITCH: (f32, f32) = (0.03, 1.1);
const FIELD_OF_VIEW: f32 = 0.42;

#[derive(Debug)]
struct Studio {
    pbr: PbrScene,
    dof: DofSettings,
    finish: FinishSettings,
}

impl PbrWorld for Studio {
    fn pbr(&self) -> &PbrScene {
        &self.pbr
    }
}

#[derive(Debug)]
pub struct PotteryScene {
    graph: Graph<Studio>,
    ibl: PassHandle<IblPass>,
    studio: Studio,
    speckle: Speckle,
    camera: Camera,
    orbit: OrbitController,
    history: CameraHistory,
    ready: bool,
}

fn studio(init: &SceneInit<'_>, speckle: &Speckle) -> Result<Studio, PbrError> {
    let mut pbr = PbrScene::new(
        init.gpu,
        PbrConfig {
            max_instances: 256,
            max_lights: 1,
            ..PbrConfig::default()
        },
    );
    pbr.sun = Sun {
        direction: table::SUN.normalize(),
        color: Vec3::new(1.0, 0.86, 0.68),
        illuminance: 9.0,
        shadows: true,
    };
    pbr.environment.sky = 0.0;
    pbr.shadows.distance = 26.0;
    pbr.shadows.first_split_near = 6.0;
    pbr.shadows.softness = 0.06;
    pbr.set_environment(init.gpu, &table::room());
    table::lay(init.gpu, &mut pbr, &speckle.view)?;
    Ok(Studio {
        pbr,
        dof: DofSettings {
            focus_distance: FIRST_LOOK.distance,
            f_stop: 0.35,
            focal_length_mm: 58.0,
            ..DofSettings::default()
        },
        finish: FinishSettings {
            exposure: 1.0,
            tonemapper: Tonemapper::AgX,
            bloom_strength: 0.03,
            grade: GradeSettings {
                contrast: 1.14,
                saturation: 1.12,
                ..GradeSettings::default()
            },
            lens: LensSettings {
                chromatic_aberration: 0.0,
                vignette: 0.35,
            },
            ..FinishSettings::default()
        },
    })
}

impl PotteryScene {
    pub const NAME: &'static str = "pottery";

    pub fn new(init: &SceneInit<'_>) -> Result<Self, ZenithError> {
        let speckle = Speckle::new(init.gpu);
        let studio = studio(init, &speckle)?;
        let mut graph = Graph::new(init.gpu, init.output_format);
        let occlusion = |_: &Studio| AoSettings {
            radius: 0.8,
            ..AoSettings::default()
        };
        let (passes, _) = add_passes(&mut graph, init.gpu, &studio.pbr, Some(occlusion), false);
        PostStack::new(passes.output, |studio: &Studio| studio.finish)
            .depth(passes.targets.depth)
            .velocity(passes.targets.velocity)
            .taa(|_: &Studio| TaaSettings::default())
            .dof(|studio: &Studio| studio.dof)
            .bloom(zenith_post::DEFAULT_BLOOM_LEVELS)
            .add(&mut graph, init.gpu)?;
        let mut orbit = OrbitController::new(FIRST_LOOK);
        orbit.min_distance = 5.0;
        orbit.max_distance = 18.0;
        Ok(Self {
            graph,
            ibl: passes.ibl,
            studio,
            speckle,
            camera: Camera {
                fov_y: FIELD_OF_VIEW,
                ..Camera::default()
            },
            orbit,
            history: CameraHistory::default(),
            ready: false,
        })
    }
}

impl Scene for PotteryScene {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn ready(&self) -> bool {
        self.ready
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        self.orbit.update(cx.input, cx.time.dt);
        let pose = &mut self.orbit.pose;
        pose.yaw = pose.yaw.clamp(-YAW, YAW);
        pose.pitch = pose.pitch.clamp(PITCH.0, PITCH.1);
        self.studio.dof.focus_distance = pose.distance;
        self.orbit.apply(&mut self.camera);
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        self.speckle.finish(cx.gpu)?;
        let (time, scale) = (cx.time, cx.render_scale);
        self.camera.jitter_px = zenith_post::jitter(time.index, scale);
        self.studio
            .pbr
            .prepare(cx.gpu, cx.assets, &self.camera, cx.output.extent)?;
        let (camera, history) = (&self.camera, &mut self.history);
        self.graph.render(cx, &self.studio, |extent| {
            history.uniform(camera, extent, time, scale)
        })?;
        let revision = self.studio.pbr.environment_maps().revision();
        self.ready = self.graph.pass_mut(self.ibl)?.baked_revision() == revision;
        Ok(())
    }

    fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
        match (command, arguments) {
            ("orbit", [yaw, pitch, distance, seconds @ ..])
                if *distance > 0.0 && seconds.len() <= 1 =>
            {
                let pose = OrbitPose {
                    yaw: *yaw,
                    pitch: *pitch,
                    distance: *distance,
                    ..FIRST_LOOK
                };
                match seconds {
                    [seconds] => self.orbit.fly_to(pose, *seconds),
                    _ => self.orbit.pose = pose,
                }
                Ok(())
            }
            ("orbit", _) => Err(ZenithError::BadCommand {
                command: command.to_owned(),
                expected: "yaw and pitch in radians, a distance above 0, then optionally seconds",
            }),
            _ => Err(ZenithError::UnknownCommand {
                scene: Self::NAME,
                command: command.to_owned(),
            }),
        }
    }
}
