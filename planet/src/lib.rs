mod air;
mod atmosphere;
mod camera;
mod commands;
mod exposure;
mod geo;
mod look;
mod lut;
mod render;
mod shaders;
mod stage;
mod stream;
mod sun;
mod textures;

pub use air::AirUniform;
pub use atmosphere::{Atmosphere, AtmosphereUniform};
pub use camera::{GROUND_RADIUS_KM, GlobeCamera, GlobePose, MAX_ALTITUDE_KM, MIN_ALTITUDE_KM};
pub use look::{Level, Look, level};
pub use render::ViewUniform;
pub use shaders::{AIR_PARTS, LUT_PARTS, VT_GROUP, planet_parts};
pub use stage::{DEFAULT_SUN_VIEW, STAGE_FOV_Y_DEGREES, StagePose};
pub use stream::{DEFAULT_BUDGET, EarthStream, TILE_ROOT};
pub use textures::Detail;

use glam::{DVec3, Mat3, Quat, UVec2};
use zenith_core::ZenithError;
use zenith_core::camera::{Camera, CameraHistory, Lens};
use zenith_core::graph::{Graph, PassError, PassHandle, TargetDesc, TargetSize};
use zenith_core::quality::{Quality, Recipe};
use zenith_core::scene::{RenderCx, Scene, SceneInit, UpdateCx};
use zenith_post::{
    DEFAULT_BLOOM_LEVELS, FinishSettings, PostStack, Taa, TaaSettings, TonemapSettings, Tonemapper,
};

use air::AirFrame;
use atmosphere::AtmospherePass;
use camera::CameraFrame;
use exposure::{Exposure, metered_luminance};
use render::{EarthBindings, FLAG_STREAM, PlanetPass, PlanetPipeline};
use sun::SunClock;
use textures::EarthTextures;

const CLOUD_DRIFT_PER_SECOND: f64 = 2.0e-5;
const CLOUD_DRIFT_PER_HOUR: f64 = 0.0017;
const FIELD_OF_VIEW_DEGREES: f64 = 40.0;
const VIGNETTE: f32 = 0.18;
const STAGE_EXPOSURE: f64 = 2.8;
const SETTLE_FRAMES: u32 = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlanetFrame {
    pub view: ViewUniform,
    pub atmosphere: AtmosphereUniform,
    pub air: AirUniform,
}

#[derive(Debug)]
pub struct PlanetWorld {
    pub frame: PlanetFrame,
    pub stream: EarthStream,
    pub finish: FinishSettings,
    pub taa: TaaSettings,
}

impl Default for AtmosphereUniform {
    fn default() -> Self {
        Atmosphere::EARTH.uniform()
    }
}

#[derive(Debug)]
pub struct PlanetScene {
    graph: Graph<PlanetWorld>,
    world: PlanetWorld,
    planet: PassHandle<PlanetPass>,
    taa: PassHandle<Taa<PlanetWorld>>,
    camera: GlobeCamera,
    history: CameraHistory,
    sun: SunClock,
    exposure: Exposure,
    exposure_value: f32,
    textures: EarthTextures,
    atmosphere: Atmosphere,
    look: Look,
    level: Level,
    cloud_phase: f64,
    extent: UVec2,
    textures_settled: bool,
    stage: Option<StagePose>,
    sun_view: DVec3,
    presentable: bool,
    last_frame: Option<CameraFrame>,
    fingerprint: Option<Fingerprint>,
    quiet_frames: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fingerprint {
    view: ViewUniform,
    atmosphere: AtmosphereUniform,
    finish: FinishSettings,
    taa: TaaSettings,
    extent: UVec2,
    render_scale: f32,
}

impl PlanetScene {
    pub const NAME: &'static str = "planet";

    pub fn new(init: &mut SceneInit<'_>) -> Result<Self, ZenithError> {
        let gpu = init.gpu;
        let mut graph = Graph::new(gpu, init.output_format);
        let hdr = graph.transient(TargetDesc::new(
            "planet.hdr",
            render::HDR_FORMAT,
            TargetSize::Render(1.0),
        ));
        let depth = graph.transient(TargetDesc::depth("planet.depth", TargetSize::Render(1.0)));
        let stream = EarthStream::new(gpu, DEFAULT_BUDGET)?;
        let pipeline = PlanetPipeline::new(gpu, stream.vt());
        let atmosphere = AtmospherePass::new(gpu, &pipeline.atmosphere_layout);
        let shared = atmosphere.planet_group();
        graph.add_pass(atmosphere);
        let textures = EarthTextures::request(init.assets, Detail::High);
        let planet = graph.add_pass(PlanetPass::new(
            gpu,
            (hdr, depth),
            pipeline,
            shared,
            &EarthBindings {
                views: textures.views(init.assets)?,
                arrivals: stream.arrivals(),
            },
        ));
        let post = PostStack::new(hdr, |world: &PlanetWorld| world.finish)
            .depth(depth)
            .taa(|world: &PlanetWorld| world.taa)
            .alpha()
            .bloom(DEFAULT_BLOOM_LEVELS)
            .add(&mut graph, gpu)?;
        let taa = post.taa.ok_or_else(|| {
            ZenithError::Pass(PassError::Failed {
                pass: "planet.post",
                message: "the post stack built no temporal anti-aliasing pass".to_owned(),
            })
        })?;
        let pose = GlobePose {
            latitude: 12.0_f64.to_radians(),
            longitude: 8.0_f64.to_radians(),
            altitude: 20_000.0,
            heading: 0.0,
            tilt: 0.0,
            roll: 0.0,
        };
        Ok(Self {
            graph,
            world: PlanetWorld {
                frame: PlanetFrame::default(),
                stream,
                finish: FinishSettings::from(TonemapSettings {
                    exposure: 1.0,
                    tonemapper: Tonemapper::PbrNeutral,
                    bloom_strength: 0.08,
                    vignette: VIGNETTE,
                    dither: true,
                }),
                taa: TaaSettings::default(),
            },
            planet,
            taa: taa.pass,
            camera: GlobeCamera::new(pose, FIELD_OF_VIEW_DEGREES.to_radians()),
            history: CameraHistory::default(),
            sun: SunClock::new(15.5, 172.0),
            exposure: Exposure::default(),
            exposure_value: 1.0,
            textures,
            atmosphere: Atmosphere::EARTH,
            look: Look::default(),
            level: level(Quality::TOP),
            cloud_phase: 0.0,
            extent: UVec2::new(1280, 720),
            textures_settled: false,
            stage: None,
            sun_view: DEFAULT_SUN_VIEW.normalize(),
            presentable: false,
            last_frame: None,
            fingerprint: None,
            quiet_frames: 0,
        })
    }

    pub fn graph(&self) -> &Graph<PlanetWorld> {
        &self.graph
    }

    pub fn camera(&self) -> &GlobeCamera {
        &self.camera
    }

    pub fn camera_mut(&mut self) -> &mut GlobeCamera {
        &mut self.camera
    }

    pub fn textures_loaded(&self, assets: &zenith_core::assets::AssetServer) -> bool {
        self.textures.loaded(assets)
    }

    pub fn stream(&self) -> &EarthStream {
        &self.world.stream
    }

    pub fn stage(&self) -> Option<&StagePose> {
        self.stage.as_ref()
    }

    pub fn frame(&self) -> CameraFrame {
        self.stage
            .as_ref()
            .map_or_else(|| self.camera.frame(self.extent), StagePose::frame)
    }

    pub fn sun_direction(&self) -> DVec3 {
        self.stage
            .as_ref()
            .map_or_else(|| self.sun.sun_direction(), |pose| pose.sun(self.sun_view))
    }

    fn view_uniform(&self, frame: &CameraFrame, sun: DVec3, air: &AirFrame) -> ViewUniform {
        let look = &self.look;
        let stream_flag = if self.world.stream.enabled() {
            FLAG_STREAM
        } else {
            0
        };
        ViewUniform {
            eye: extend(frame.eye, look.sun_intensity),
            right: extend(frame.scaled_right(), 0.0),
            up: extend(frame.scaled_up(), self.cloud_phase as f32),
            forward: extend(frame.forward, look.cloud_altitude),
            sun: extend(sun, look.sun_disc),
            surface: [
                look.relief,
                look.glint_roughness(),
                self.exposure_value,
                look.shallow,
            ],
            lights: [
                look.cities,
                look.night_ambient,
                look.cloud_fade,
                look.cloud_opacity,
            ],
            sky: [look.stars, look.milky_way, look.cloud_shadow, look.airglow],
            celestial: self.sun.celestial_rows(),
            flags: [look.flags(self.level) | stream_flag, 0, 0, 0],
            stream: [self.world.stream.clock(), stream::FADE_SECONDS, 0.0, 0.0],
            lens: [frame.center.x as f32, frame.center.y as f32, 0.0, 0.0],
            halo: [look.halo[0], look.halo[1], look.halo[2], 0.0],
            air: extend(air.azimuth_axis(), air.distance as f32),
        }
    }
}

fn extend(vector: DVec3, w: f32) -> [f32; 4] {
    let v = vector.as_vec3();
    [v.x, v.y, v.z, w]
}

fn core_camera(frame: &CameraFrame, jitter_px: glam::Vec2) -> Camera {
    let basis = Mat3::from_cols(
        frame.right.as_vec3(),
        frame.up.as_vec3(),
        -frame.forward.as_vec3(),
    );
    Camera {
        position: frame.eye.as_vec3(),
        rotation: Quat::from_mat3(&basis).normalize(),
        fov_y: (2.0 * frame.tan_half.y.atan()) as f32,
        near: 1.0,
        jitter_px,
        lens: Lens::Shifted {
            aspect: (frame.tan_half.x / frame.tan_half.y) as f32,
            center: frame.center.as_vec2(),
        },
    }
}

impl Scene for PlanetScene {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn set_quality(&mut self, quality: Quality) -> Recipe {
        self.level = level(quality);
        Recipe::scaled(self.level.render_percent as f32 / 100.0)
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        let dt = f64::from(cx.time.dt);
        self.extent = cx.output_extent.max(UVec2::ONE);
        if self.stage.is_none() {
            self.camera.update(cx.input, dt, self.extent);
        }
        let hours = self.sun.advance(dt);
        let frame = self.frame();
        let moving = self.camera.drift && self.last_frame.is_some_and(|last| last != frame);
        self.last_frame = Some(frame);
        let drift = if moving {
            dt * CLOUD_DRIFT_PER_SECOND
        } else {
            0.0
        };
        self.cloud_phase =
            (self.cloud_phase + drift + hours * CLOUD_DRIFT_PER_HOUR).rem_euclid(1.0);
        if self.textures.update(cx.assets)? {
            let bindings = EarthBindings {
                views: self.textures.views(cx.assets)?,
                arrivals: self.world.stream.arrivals(),
            };
            self.graph.pass_mut(self.planet)?.rebind(cx.gpu, &bindings);
        }
        self.textures_settled = self.textures.settled(cx.assets);
        let loaded = self.textures.loaded(cx.assets);
        if loaded && !self.presentable {
            self.history.reset();
            self.graph.pass_mut(self.taa)?.reset();
        }
        self.presentable = loaded;
        let extent = self.extent;
        let destination = self
            .camera
            .destination()
            .filter(|_| self.stage.is_none())
            .map(|(camera, progress)| (camera.frame(extent), progress));
        self.world.stream.update(
            cx.gpu,
            cx.assets,
            cx.time.dt,
            &frame,
            self.extent,
            destination,
        )?;
        self.exposure_value = if self.stage.is_some() {
            self.exposure.fixed(STAGE_EXPOSURE)
        } else {
            let metered = metered_luminance(&frame, self.sun_direction(), self.extent);
            self.exposure.update(metered, dt)
        };
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        self.extent = cx.output.extent.max(UVec2::ONE);
        let frame = self.frame();
        let sun = self.sun_direction();
        let air = AirFrame::new(frame.eye, sun);
        self.world.frame.view = self.view_uniform(&frame, sun, &air);
        self.world.frame.atmosphere = self.atmosphere.uniform();
        self.world.frame.air =
            air.uniform(self.atmosphere.bottom_radius + self.look.cloud_altitude);
        self.world.finish.exposure = self.exposure_value;
        self.world.finish.lens.vignette = if self.stage.is_some() { 0.0 } else { VIGNETTE };
        let mut view = self.world.frame.view;
        view.stream[0] = 0.0;
        let fingerprint = Fingerprint {
            view,
            atmosphere: self.world.frame.atmosphere,
            finish: self.world.finish,
            taa: self.world.taa,
            extent: self.extent,
            render_scale: cx.render_scale,
        };
        let still = self.textures_settled
            && self.world.stream.quiet()
            && self.fingerprint == Some(fingerprint);
        self.quiet_frames = if still {
            self.quiet_frames.saturating_add(1)
        } else {
            0
        };
        self.fingerprint = Some(fingerprint);
        let jitter = zenith_post::jitter(cx.time.index, cx.render_scale);
        let camera = core_camera(&frame, jitter);
        let (time, scale) = (cx.time, cx.render_scale);
        let history = &mut self.history;
        self.graph.render(cx, &self.world, |extent| {
            history.uniform(&camera, extent, time, scale)
        })?;
        Ok(())
    }

    fn ready(&self) -> bool {
        self.textures_settled && self.world.stream.ready()
    }

    fn presentable(&self) -> bool {
        self.presentable
    }

    fn settled(&self) -> bool {
        self.quiet_frames >= SETTLE_FRAMES
    }

    fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
        self.run_command(command, arguments)
    }

    fn query(&self, query: &str, values: &mut [f32]) -> Result<usize, ZenithError> {
        self.run_query(query, values)
    }
}

#[cfg(test)]
mod tests {
    use zenith_core::shader;

    use super::*;

    #[test]
    fn lut_shaders_are_valid_wgsl() {
        shader::check_wgsl("planet.luts", &LUT_PARTS).unwrap();
    }

    #[test]
    fn air_shader_is_valid_wgsl() {
        shader::check_wgsl("planet.air", &AIR_PARTS).unwrap();
    }

    #[test]
    fn planet_shader_is_valid_wgsl() {
        let chunk = zenith_stream::VirtualTexture::wgsl(VT_GROUP);
        shader::check_wgsl("planet", &planet_parts(&chunk)).unwrap();
    }

    #[test]
    fn view_uniform_matches_the_wgsl_layout() {
        assert_eq!(std::mem::size_of::<ViewUniform>(), 16 * 16);
        assert_eq!(std::mem::size_of::<AirUniform>(), 16);
        assert_eq!(std::mem::size_of::<AtmosphereUniform>(), 5 * 16);
    }

    #[test]
    fn core_camera_looks_along_the_globe_frame() {
        let extent = UVec2::new(640, 360);
        let frame = GlobeCamera::new(
            GlobePose {
                latitude: 0.4,
                longitude: 1.0,
                altitude: 800.0,
                heading: 0.3,
                tilt: 0.0,
                roll: 0.1,
            },
            0.7,
        )
        .frame(extent);
        let camera = core_camera(&frame, glam::Vec2::ZERO);
        assert!((camera.fov_y - 0.7).abs() < 1e-6);
        assert_eq!(
            camera.projection(extent),
            Camera {
                lens: Lens::Centered,
                ..camera
            }
            .projection(extent)
        );
        assert!(camera.forward().distance(frame.forward.as_vec3()) < 1e-5);
        assert!((camera.rotation * glam::Vec3::Y).distance(frame.up.as_vec3()) < 1e-5);
    }
}
