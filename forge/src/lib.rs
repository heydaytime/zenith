mod floor;
mod lights;
mod look;
mod rng;
mod set;
pub mod shapes;
pub mod shots;

use std::f32::consts::FRAC_PI_2;

use zenith_core::assets::{AssetError, AssetServer};
use zenith_core::camera::{Camera, CameraHistory, OrbitController};
use zenith_core::glam::{Affine3A, Vec2, Vec3};
use zenith_core::graph::{Graph, PassHandle};
use zenith_core::input::InputState;
use zenith_core::mesh::{MeshData, plane};
use zenith_core::scene::{RenderCx, Scene, SceneInit, UpdateCx};
use zenith_core::{Gpu, ZenithError};
use zenith_gltf::{GltfError, Model, ModelLoad};
use zenith_pbr::material::{
    MaterialDesc, MaterialTextures, Sampling, TextureSource, gltf_tangents,
};
use zenith_pbr::passes::IblPass;
use zenith_pbr::{CAMERA_VIEW, Instance, PbrConfig, PbrError, PbrScene, PbrWorld, add_passes};
use zenith_post::{AoSettings, DEFAULT_BLOOM_LEVELS, Getter, PostStack, Taa};

pub use floor::{FLOOR_PARTS, FloorLook, FloorTextures};
use lights::{LIGHTS_MAX, Rig};
pub use look::{Look, PostLook, VIEWS, sun_direction};
use set::{EMBER, GOLD, HELMET_GROUP, HERO, INSTANCES_MAX, Set};
use shots::{FRONT, Pose, Shot, evaluate};

pub const HDRI: &str = "cache/hdri/belfast_sunset_puresky_2k.hdr";
pub const HELMET: &str = "cache/models/DamagedHelmet.glb";
pub const FETCH_HINT: &str = "run `bun tools/bootstrap.ts` in the Zenith folder to fetch it";
const PEDESTAL_TOP: f32 = 1.22;
const HELMET_RADIUS: f32 = 0.95;
const HELMET_TILT: f32 = -0.22;
const FLOOR_SIZE: f32 = 360.0;
const SENSOR_HALF_HEIGHT_MM: f32 = 12.0;

#[derive(Debug)]
pub struct ForgeWorld {
    pub pbr: PbrScene,
    pub post: PostLook,
}

impl PbrWorld for ForgeWorld {
    fn pbr(&self) -> &PbrScene {
        &self.pbr
    }
}

fn hint(error: ZenithError) -> ZenithError {
    match error {
        ZenithError::Asset(AssetError::Io { path, message }) if path.starts_with("cache/") => {
            ZenithError::Asset(AssetError::Io {
                message: format!("{message}; {FETCH_HINT}"),
                path,
            })
        }
        other => other,
    }
}

fn pbr_error(error: PbrError) -> ZenithError {
    hint(error.into())
}

fn gltf_error(error: GltfError) -> ZenithError {
    hint(error.into())
}

#[derive(Debug)]
struct Built {
    graph: Graph<ForgeWorld>,
    ibl: PassHandle<IblPass>,
    taa: Option<PassHandle<Taa<ForgeWorld>>>,
}

fn build(
    gpu: &Gpu,
    output_format: zenith_core::wgpu::TextureFormat,
    world: &ForgeWorld,
    look: &Look,
) -> Result<Built, ZenithError> {
    let mut graph = Graph::new(gpu, output_format);
    let occlusion: Option<Getter<ForgeWorld, AoSettings>> =
        look.ao.then_some(|world: &ForgeWorld| world.post.ao);
    let (passes, _) = add_passes(&mut graph, gpu, &world.pbr, occlusion, look.reflect);
    let targets = passes.targets;
    let mut stack = PostStack::new(passes.output, |world: &ForgeWorld| world.post.finish)
        .depth(targets.depth)
        .velocity(targets.velocity)
        .bloom(DEFAULT_BLOOM_LEVELS);
    if look.taa {
        stack = stack.taa(|world: &ForgeWorld| world.post.taa);
    }
    if look.dof {
        stack = stack.dof(|world: &ForgeWorld| world.post.dof);
    }
    let post = stack.add(&mut graph, gpu)?;
    Ok(Built {
        graph,
        ibl: passes.ibl,
        taa: post.taa.map(|taa| taa.pass),
    })
}

fn floor_mesh() -> MeshData {
    let mut mesh = plane(FLOOR_SIZE, 36);
    let repeats = FLOOR_SIZE / FloorLook::default().span;
    for vertex in &mut mesh.vertices {
        vertex.uv = [vertex.uv[0] * repeats, vertex.uv[1] * repeats];
    }
    gltf_tangents(&mut mesh);
    mesh
}

fn add_static(
    gpu: &Gpu,
    scene: &mut PbrScene,
    mesh: &MeshData,
    material: MaterialDesc,
    transform: Affine3A,
    shadows: bool,
) -> Result<(), PbrError> {
    let mesh = scene.add_mesh(gpu, mesh)?;
    let material = scene.add_material(gpu, material)?;
    let batch = scene.add_batch(mesh, material, 1, shadows)?;
    scene.push_instance(batch, &Instance::new(transform))?;
    Ok(())
}

fn add_set(gpu: &Gpu, scene: &mut PbrScene, floor: &FloorTextures) -> Result<(), PbrError> {
    add_static(
        gpu,
        scene,
        &floor_mesh(),
        MaterialDesc {
            metallic: 1.0,
            roughness: 1.0,
            textures: MaterialTextures {
                base_color: Some(TextureSource::View(floor.base_color.clone())),
                metallic_roughness: Some(TextureSource::View(floor.surface.clone())),
                normal: Some(TextureSource::View(floor.normal.clone())),
                ..MaterialTextures::default()
            },
            sampling: Sampling::default(),
            ..MaterialDesc::default()
        },
        Affine3A::IDENTITY,
        false,
    )?;
    add_static(
        gpu,
        scene,
        &shapes::pedestal(),
        MaterialDesc {
            base_color: [0.02, 0.021, 0.024, 1.0],
            metallic: 0.0,
            roughness: 0.14,
            ..MaterialDesc::default()
        },
        Affine3A::IDENTITY,
        true,
    )?;
    let gold = MaterialDesc {
        base_color: [GOLD[0], GOLD[1], GOLD[2], 1.0],
        metallic: 1.0,
        roughness: 0.18,
        ..MaterialDesc::default()
    };
    add_static(
        gpu,
        scene,
        &shapes::ring(0.87, 0.035, 0.03, 96),
        gold.clone(),
        Affine3A::from_translation(Vec3::new(0.0, PEDESTAL_TOP - 0.06, 0.0)),
        true,
    )?;
    add_static(
        gpu,
        scene,
        &shapes::ring(1.255, 0.03, 0.025, 128),
        gold,
        Affine3A::from_translation(Vec3::new(0.0, 0.11, 0.0)),
        true,
    )?;
    add_static(
        gpu,
        scene,
        &shapes::ring(0.5, 0.03, 0.012, 96),
        MaterialDesc {
            base_color: [0.0, 0.0, 0.0, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            emissive: EMBER,
            emissive_strength: 12.0,
            ..MaterialDesc::default()
        },
        Affine3A::from_translation(Vec3::new(0.0, PEDESTAL_TOP, 0.0)),
        false,
    )
}

fn interacting(input: &InputState) -> bool {
    input.drag_delta() != Vec2::ZERO
        || input.wheel_delta() != 0.0
        || (input.pinch_ratio() - 1.0).abs() > 1.0e-4
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Playing {
    index: usize,
    elapsed: f32,
    chain: bool,
}

#[derive(Debug)]
pub struct ForgeScene {
    built: Built,
    next: Option<Built>,
    world: ForgeWorld,
    camera: Camera,
    orbit: OrbitController,
    history: CameraHistory,
    set: Set,
    rig: Rig,
    look: Look,
    shots: [Shot; 6],
    playing: Option<Playing>,
    shot_status: [f32; 2],
    helmet_load: Option<ModelLoad>,
    helmet: Option<Model>,
    rebuild: bool,
    seconds: f32,
    baked: bool,
    ready: bool,
    floor: FloorTextures,
}

impl ForgeScene {
    pub const NAME: &'static str = "forge";

    pub fn new(init: &mut SceneInit<'_>) -> Result<Self, ZenithError> {
        let gpu = init.gpu;
        let mut pbr = PbrScene::new(
            gpu,
            PbrConfig {
                max_instances: INSTANCES_MAX + LIGHTS_MAX + 256,
                max_lights: LIGHTS_MAX,
                ..PbrConfig::default()
            },
        );
        let floor = FloorTextures::new(gpu, &FloorLook::default());
        add_set(gpu, &mut pbr, &floor).map_err(pbr_error)?;
        let mut set = Set::new(gpu, &mut pbr, 0x5eed).map_err(pbr_error)?;
        let rig = Rig::new(gpu, &mut pbr, set.monoliths(), 0xe5e7).map_err(pbr_error)?;
        let look = Look::default();
        set.set_instances(&mut pbr, look.instances)
            .map_err(pbr_error)?;
        pbr.load_environment(init.assets, HDRI);
        let helmet_load = Some(ModelLoad::start(init.assets, HELMET));
        let world = ForgeWorld {
            pbr,
            post: PostLook::default(),
        };
        let built = build(gpu, init.output_format, &world, &look)?;
        let mut orbit = OrbitController::new(VIEWS[0]);
        orbit.min_distance = 1.2;
        orbit.max_distance = 90.0;
        orbit.damping = 3.0;
        orbit.auto_rotate = look.spin;
        let mut camera = Camera::default();
        orbit.apply(&mut camera);
        let mut scene = Self {
            built,
            next: None,
            world,
            camera,
            orbit,
            history: CameraHistory::default(),
            set,
            rig,
            look,
            shots: shots::shots(),
            playing: None,
            shot_status: [-1.0, 0.0],
            helmet_load,
            helmet: None,
            rebuild: false,
            seconds: 0.0,
            baked: false,
            ready: false,
            floor,
        };
        scene.apply_look();
        Ok(scene)
    }

    pub fn pbr(&self) -> &PbrScene {
        &self.world.pbr
    }

    pub fn camera(&self) -> &Camera {
        &self.camera
    }

    fn apply_look(&mut self) {
        self.look.apply(&mut self.world.pbr, &mut self.world.post);
        self.orbit.auto_rotate = self.look.spin;
    }

    fn poll_helmet(&mut self, gpu: &Gpu, assets: &mut AssetServer) -> Result<(), ZenithError> {
        if let Some(load) = &mut self.helmet_load
            && let Some(model) = load
                .poll(gpu, assets, &mut self.world.pbr)
                .map_err(gltf_error)?
        {
            let scale = HELMET_RADIUS / model.bounds.radius.max(1.0e-3);
            let root = Affine3A::from_translation(HERO)
                * Affine3A::from_rotation_y(FRAC_PI_2 - FRONT)
                * Affine3A::from_rotation_x(HELMET_TILT)
                * Affine3A::from_scale(Vec3::splat(scale))
                * Affine3A::from_translation(-model.bounds.center);
            model
                .spawn(&mut self.world.pbr, root, HELMET_GROUP, true)
                .map_err(gltf_error)?;
            self.helmet = Some(model);
            self.helmet_load = None;
        }
        if let Some(model) = &self.helmet {
            model.check(assets).map_err(gltf_error)?;
        }
        Ok(())
    }

    fn focus_distance(&self) -> f32 {
        self.look
            .focus
            .unwrap_or_else(|| self.camera.position.distance(self.orbit.pose.target))
    }

    fn assets_ready(&self, assets: &AssetServer) -> bool {
        self.baked
            && self
                .helmet
                .as_ref()
                .is_some_and(|model| model.textures_loading(assets) == 0)
    }

    fn start_shot(&mut self, index: usize, chain: bool) -> Result<(), ZenithError> {
        self.playing = Some(Playing {
            index,
            elapsed: 0.0,
            chain,
        });
        self.seconds = self.shots[index].world;
        self.shot_status = [index as f32, 0.0];
        self.history.reset();
        if let Some(taa) = self.built.taa {
            self.built.graph.pass_mut(taa)?.reset();
        }
        self.frame(&evaluate(&self.shots[index], 0.0));
        Ok(())
    }

    fn frame(&mut self, pose: &Pose) {
        self.camera.position = pose.eye;
        self.camera.aim(pose.target, Vec3::Y);
        self.camera.fov_y = pose.fov_y;
        let dof = &mut self.world.post.dof;
        dof.focus_distance = pose.focus;
        dof.f_stop = pose.f_stop;
        dof.focal_length_mm = SENSOR_HALF_HEIGHT_MM / (pose.fov_y * 0.5).tan();
    }

    fn camera_pose(&self) -> Pose {
        Pose {
            eye: self.camera.position,
            target: self.camera.position + self.camera.forward() * self.focus_distance(),
            fov_y: self.camera.fov_y,
            focus: self.focus_distance(),
            f_stop: self.look.f_stop,
        }
    }

    fn advance_shot(&mut self, dt: f32, input: &InputState) -> Result<bool, ZenithError> {
        let Some(mut playing) = self.playing else {
            return Ok(false);
        };
        if interacting(input) {
            self.orbit.pose = self.camera_pose().orbit();
            self.playing = None;
            return Ok(false);
        }
        let shot = self.shots[playing.index];
        playing.elapsed = (playing.elapsed + dt).min(shot.seconds);
        if playing.elapsed >= shot.seconds && playing.chain && playing.index + 1 < self.shots.len()
        {
            self.start_shot(playing.index + 1, true)?;
            return Ok(true);
        }
        self.shot_status = [playing.index as f32, playing.elapsed / shot.seconds];
        self.playing = Some(playing);
        self.frame(&evaluate(&shot, playing.elapsed));
        Ok(true)
    }

    fn free_camera(&mut self, dt: f32, input: &InputState) {
        self.orbit.update(input, dt);
        self.orbit.apply(&mut self.camera);
        let fov_y = self.look.fov.to_radians();
        self.frame(&Pose {
            eye: self.camera.position,
            target: self.orbit.pose.target,
            fov_y,
            focus: self.focus_distance(),
            f_stop: self.look.f_stop,
        });
    }
}

impl Scene for ForgeScene {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn ready(&self) -> bool {
        self.ready
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        if self.rebuild {
            let format = self.built.graph.output_format();
            self.next = Some(build(cx.gpu, format, &self.world, &self.look)?);
            self.rebuild = false;
        }
        if cx.gpu.compiling() == 0
            && let Some(next) = self.next.take()
        {
            self.built = next;
        }
        self.poll_helmet(cx.gpu, cx.assets)?;
        let dt = cx.time.dt;
        if !self.advance_shot(dt, cx.input)? {
            self.free_camera(dt, cx.input);
        }
        self.seconds += dt * self.look.speed;
        let pbr = &mut self.world.pbr;
        Set::animate(pbr, self.seconds).map_err(pbr_error)?;
        self.rig
            .set_lights(pbr, self.look.lights, self.seconds, self.look.glow)
            .map_err(pbr_error)?;
        self.ready = self.assets_ready(cx.assets);
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        self.floor.bake(cx.gpu)?;
        let (time, scale) = (cx.time, cx.render_scale);
        self.camera.jitter_px = if self.built.taa.is_some() {
            zenith_post::jitter(time.index, scale)
        } else {
            Vec2::ZERO
        };
        self.world
            .pbr
            .prepare(cx.gpu, cx.assets, &self.camera, cx.output.extent)
            .map_err(pbr_error)?;
        let (camera, history) = (&self.camera, &mut self.history);
        self.built.graph.render(cx, &self.world, |extent| {
            history.uniform(camera, extent, time, scale)
        })?;
        let revision = self.world.pbr.environment_maps().revision();
        let baked = self.built.graph.pass_mut(self.built.ibl)?.baked_revision();
        self.baked = revision > 0 && baked == revision;
        Ok(())
    }

    fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
        let change = self.look.command(command, arguments)?;
        if change.rebuild {
            self.rebuild = true;
        }
        if let Some((pose, seconds)) = change.view {
            if self.playing.take().is_some() {
                self.orbit.pose = self.camera_pose().orbit();
            }
            self.orbit.fly_to(pose, seconds);
        }
        if let Some((index, chain)) = change.shot {
            self.start_shot(index, chain)?;
        }
        if change.instances {
            self.set
                .set_instances(&mut self.world.pbr, self.look.instances)
                .map_err(pbr_error)?;
        }
        self.apply_look();
        Ok(())
    }

    fn query(&self, query: &str, values: &mut [f32]) -> Result<usize, ZenithError> {
        let answer = match query {
            "focus" => self.world.post.dof.focus_distance,
            "lights" => self.world.pbr.lights.len() as f32,
            "instances" => self.set.instances() as f32,
            "visible" => self.world.pbr.visible_count(CAMERA_VIEW) as f32,
            "ready" => f32::from(u8::from(self.ready)),
            "view" => self.look.view as f32,
            "shot" => {
                let written = values.len().min(self.shot_status.len());
                values[..written].copy_from_slice(&self.shot_status[..written]);
                return Ok(written);
            }
            _ => {
                return Err(ZenithError::UnknownQuery {
                    scene: Self::NAME,
                    query: query.to_owned(),
                });
            }
        };
        match values.first_mut() {
            Some(slot) => {
                *slot = answer;
                Ok(1)
            }
            None => Ok(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_core::glam::Quat;

    #[test]
    fn floor_shader_is_valid_wgsl() {
        zenith_core::shader::check_wgsl("forge.floor", &FLOOR_PARTS).unwrap();
    }

    #[test]
    fn the_helmet_faces_the_default_view() {
        let eye = VIEWS[0].eye();
        let toward = Vec3::new(eye.x, 0.0, eye.z).normalize();
        let facing = Quat::from_rotation_y(FRAC_PI_2 - FRONT) * Vec3::Z;
        assert!(facing.dot(toward) > 0.95, "{facing} {toward}");
    }
}
