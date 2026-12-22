mod director;
mod look;
mod reel;
mod sky;

pub use director::{SHAPE_NAMES, SHAPES};
pub use look::VIEWS;
pub use reel::{CUES, Cue, LENGTH as REEL_SECONDS, REEL_COUNT, SHOTS, Shot};
pub use sky::SkyUniform;

use director::{Director, Pull};
use reel::Reel;
use zenith_core::camera::{Camera, CameraRig, OrbitController, OrbitPose};
use zenith_core::glam::{UVec2, Vec2, Vec3};
use zenith_core::graph::{Graph, TargetDesc, TargetSize};
use zenith_core::input::{InputState, Key};
use zenith_core::scene::{RenderCx, Scene, SceneInit, UpdateCx};
use zenith_core::{ZenithError, wgpu};
use zenith_fx::{
    Dynamics, Impulse, MAX_PARTICLES, ParticleConfig, ParticlePasses, ParticleSystem,
    ParticleTarget, ParticleTargets, PassNames, SimulatePass, add_particle_passes,
};
use zenith_post::{DEFAULT_BLOOM_LEVELS, FinishSettings, PostStack};

pub const SHAPES_SOURCE: &str = include_str!("shapes.wgsl");
pub const SKY_PARTS: [&str; 5] = sky::PARTS;
pub const DEFAULT_COUNT: u32 = 1 << 20;
pub const DEFAULT_SEED: u32 = 7;
pub const PARTICLE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const STEP_SECONDS: f32 = 1.0 / 120.0;
pub const MAX_STEPS: u32 = 6;

const POINTER_STRENGTH: f32 = 26.0;
const BURST_SPEED: f32 = 6.5;
const BURST_HEAT: f32 = 0.3;
const BURST_SWIRL: f32 = 2.5;
const BURST_RANGE: f32 = 1.4;
const FLASH: f32 = 6.0;
const VIEW_FLIGHT_SECONDS: f32 = 2.5;
const STAR_BRIGHTNESS: f32 = 1.0;
const STAR_DENSITY: f32 = 0.012;
const HAZE_SMOOTHING: f32 = 0.5;
const PITCH_LIMIT: f32 = 1.54;

#[derive(Debug)]
pub struct NebulaWorld {
    pub particles: ParticleSystem,
    pub sky: SkyUniform,
    pub post: FinishSettings,
}

fn finish_of(world: &NebulaWorld) -> FinishSettings {
    world.post
}

fn particles_of(world: &NebulaWorld) -> &ParticleSystem {
    &world.particles
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ScriptedPull {
    screen: Vec2,
    strength: f32,
}

#[derive(Debug)]
pub struct NebulaScene {
    graph: Graph<NebulaWorld>,
    world: NebulaWorld,
    rig: CameraRig,
    director: Director,
    passes: ParticlePasses<NebulaWorld>,
    pending_count: Option<u32>,
    scripted_pull: Option<ScriptedPull>,
    brightness: f32,
    size: f32,
    dust: f32,
    view: usize,
    reel: Option<Reel>,
    started: bool,
}

fn arguments<const N: usize>(
    command: &str,
    values: &[f32],
    expected: &'static str,
) -> Result<[f32; N], ZenithError> {
    <[f32; N]>::try_from(values).map_err(|_| ZenithError::BadCommand {
        command: command.to_owned(),
        expected,
    })
}

fn bad(command: &str, expected: &'static str) -> ZenithError {
    ZenithError::BadCommand {
        command: command.to_owned(),
        expected,
    }
}

fn index(
    command: &str,
    value: f32,
    limit: u32,
    expected: &'static str,
) -> Result<u32, ZenithError> {
    if value.fract() != 0.0 || value < 0.0 || value >= limit as f32 {
        return Err(bad(command, expected));
    }
    Ok(value as u32)
}

fn non_negative(command: &str, value: f32, expected: &'static str) -> Result<f32, ZenithError> {
    if value.is_finite() && value >= 0.0 {
        Ok(value)
    } else {
        Err(bad(command, expected))
    }
}

fn live_pull(input: &InputState) -> Option<(i32, Vec2, f32)> {
    let shift = input.is_down(Key::Shift);
    let alt = input.is_down(Key::Alt);
    input.active_pointers().find_map(|pointer| {
        let secondary = pointer.buttons & 2 != 0;
        let modified = pointer.buttons & 1 != 0 && (shift || alt);
        (secondary || modified).then_some((
            pointer.id,
            pointer.position,
            if alt { -1.0 } else { 1.0 },
        ))
    })
}

fn fill(values: &mut [f32], source: &[f32]) -> usize {
    let written = values.len().min(source.len());
    values[..written].copy_from_slice(&source[..written]);
    written
}

impl NebulaScene {
    pub const NAME: &'static str = "nebula";

    pub fn new(init: &mut SceneInit<'_>) -> Result<Self, ZenithError> {
        let gpu = init.gpu;
        let mut particles = ParticleSystem::new(
            gpu,
            &ParticleConfig {
                count: DEFAULT_COUNT,
                seed: DEFAULT_SEED,
                step: STEP_SECONDS,
                max_steps: MAX_STEPS,
                shapes: SHAPES_SOURCE,
                target_format: PARTICLE_FORMAT,
            },
        )?;
        particles.sprites = look::sprites(DEFAULT_COUNT, 1.0, 1.0, look::DUST)?;
        particles.dynamics = Dynamics {
            max_speed: 30.0,
            heat_rate: 0.8,
            size_rate: 3.0,
        };
        let mut graph = Graph::new(gpu, init.output_format);
        let accumulation = graph.history(TargetDesc::new(
            "nebula.particles",
            PARTICLE_FORMAT,
            TargetSize::Render(1.0),
        ));
        let haze = sky::haze_targets(&mut graph);
        let hdr = graph.transient(TargetDesc::new(
            "nebula.hdr",
            gpu.hdr_format(),
            TargetSize::Render(1.0),
        ));
        graph.add_pass(SimulatePass::new("nebula.simulate", particles_of));
        let passes = add_particle_passes(
            &mut graph,
            gpu,
            &particles,
            particles_of,
            ParticleTargets {
                sharp: ParticleTarget::Trails(accumulation),
                haze: &haze.map(ParticleTarget::Trails),
            },
            PassNames {
                splat: "nebula.splat",
                sprites: "nebula.sprites",
            },
        )?;
        graph.pass_mut(passes.splat)?.haze_smoothing = HAZE_SMOOTHING;
        sky::add_pass(&mut graph, gpu, accumulation, haze, hdr);
        PostStack::new(hdr, finish_of)
            .bloom(DEFAULT_BLOOM_LEVELS)
            .add(&mut graph, gpu)?;
        let mut orbit = OrbitController::new(look::VIEWS[0]);
        orbit.min_distance = 1.5;
        orbit.max_distance = 80.0;
        orbit.auto_rotate = 0.035;
        orbit.damping = 3.5;
        let camera = Camera {
            fov_y: 42.0_f32.to_radians(),
            near: 0.05,
            ..Camera::default()
        };
        Ok(Self {
            graph,
            world: NebulaWorld {
                particles,
                sky: SkyUniform::new(STAR_BRIGHTNESS, STAR_DENSITY),
                post: look::finish(),
            },
            rig: CameraRig::new(camera, orbit),
            director: Director::new(0),
            passes,
            pending_count: None,
            scripted_pull: None,
            brightness: 1.0,
            size: 1.0,
            dust: look::DUST,
            view: 0,
            reel: None,
            started: false,
        })
    }

    pub fn graph(&self) -> &Graph<NebulaWorld> {
        &self.graph
    }

    pub fn world(&self) -> &NebulaWorld {
        &self.world
    }

    fn refresh_sprites(&mut self) -> Result<(), ZenithError> {
        self.world.particles.sprites = look::sprites(
            self.world.particles.count(),
            self.brightness,
            self.size,
            self.dust,
        )?;
        Ok(())
    }

    fn shape(&mut self, shape: u32) {
        if self.started {
            self.director.morph_to(shape);
        } else {
            self.director.jump_to(shape);
        }
    }

    fn view(&mut self, view: usize, seconds: f32) {
        self.view = view;
        let pose = look::VIEWS[view];
        if seconds > 0.0 && self.started {
            self.rig.orbit.fly_to(pose, seconds);
        } else {
            self.rig.orbit.pose = pose;
            self.rig.orbit.apply(&mut self.rig.camera);
        }
    }

    fn fly(&mut self, command: &str, values: &[f32]) -> Result<(), ZenithError> {
        let (yaw, pitch, distance, seconds, target) = match values {
            [yaw, pitch, distance, seconds] => (*yaw, *pitch, *distance, *seconds, Vec3::ZERO),
            [yaw, pitch, distance, seconds, x, y, z] => {
                (*yaw, *pitch, *distance, *seconds, Vec3::new(*x, *y, *z))
            }
            _ => {
                return Err(bad(
                    command,
                    "yaw, pitch, distance, seconds and an optional target x, y, z",
                ));
            }
        };
        let seconds = non_negative(command, seconds, "non-negative flight seconds")?;
        let orbit = &mut self.rig.orbit;
        let pose = OrbitPose {
            target,
            distance: distance.clamp(orbit.min_distance, orbit.max_distance),
            yaw,
            pitch: pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT),
        };
        orbit.fly_to(pose, seconds);
        Ok(())
    }

    fn play(&mut self, shot: usize) -> Result<(), ZenithError> {
        let opening = SHOTS[shot];
        self.pending_count = Some(REEL_COUNT);
        self.world
            .particles
            .restart(DEFAULT_SEED, f64::from(opening.start));
        self.world.particles.speed = 1.0;
        self.world.post = look::finish();
        self.world.sky = SkyUniform::new(STAR_BRIGHTNESS, STAR_DENSITY);
        self.director = Director::new(opening.shape);
        self.director.cycle_seconds = 0.0;
        self.scripted_pull = None;
        self.brightness = 1.0;
        self.size = 1.0;
        self.dust = look::DUST;
        self.refresh_sprites()?;
        let splat = self.graph.pass_mut(self.passes.splat)?;
        splat.trail_decay = 0.0;
        splat.haze_smoothing = HAZE_SMOOTHING;
        let orbit = &mut self.rig.orbit;
        orbit.auto_rotate = 0.0;
        orbit.pose = opening.pose;
        orbit.fly_to(opening.pose, 0.0);
        orbit.apply(&mut self.rig.camera);
        self.reel = Some(Reel::starting(shot));
        Ok(())
    }

    fn run_reel(&mut self, dt: f32) -> Result<(), ZenithError> {
        let Some(mut reel) = self.reel else {
            return Ok(());
        };
        for cue in reel.due() {
            self.run_command(cue.command, cue.values)?;
        }
        reel.advance(dt);
        self.reel = (!reel.finished()).then_some(reel);
        Ok(())
    }

    fn burst(&mut self, strength: f32) {
        self.director.shock(strength);
        self.world.particles.kick(Impulse {
            center: Vec3::ZERO,
            speed: BURST_SPEED * strength,
            heat: BURST_HEAT * strength.abs().min(2.0),
            range: BURST_RANGE,
            swirl: BURST_SWIRL * strength,
        });
    }

    fn keys(&mut self, input: &InputState) {
        if input.was_pressed(Key::Space) {
            self.burst(1.0);
        }
        if input.was_pressed(Key::M) {
            self.director.morph_to(self.director.target() + 1);
        }
        if input.was_pressed(Key::V) {
            self.view((self.view + 1) % look::VIEWS.len(), VIEW_FLIGHT_SECONDS);
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one flat table of every scene command keeps the vocabulary in one place"
    )]
    fn run_command(&mut self, command: &str, values: &[f32]) -> Result<(), ZenithError> {
        match command {
            "count" => {
                let [count] = arguments(command, values, "one particle count")?;
                let count = index(
                    command,
                    count,
                    MAX_PARTICLES + 1,
                    "a whole count in 1..=16777216",
                )?;
                if count == 0 {
                    return Err(bad(command, "a whole count in 1..=16777216"));
                }
                self.pending_count = Some(count);
            }
            "shape" => {
                let [shape] = arguments(command, values, "one shape index")?;
                self.shape(index(command, shape, SHAPES, "a shape index in 0..4")?);
            }
            "morph" => {
                let [seconds] = arguments(command, values, "morph seconds")?;
                self.director.morph_seconds =
                    non_negative(command, seconds, "non-negative seconds")?;
            }
            "cycle" => {
                let [seconds] = arguments(command, values, "cycle seconds (0 stops)")?;
                self.director.cycle_seconds =
                    non_negative(command, seconds, "non-negative seconds")?;
            }
            "path" => {
                let [swirl, lift, wave] =
                    arguments(command, values, "morph swirl radians, lift and wave order")?;
                self.director.swirl = swirl;
                self.director.lift = lift;
                self.director.wave = non_negative(command, wave, "a wave order in 0..1")?.min(1.0);
            }
            "fly" => self.fly(command, values)?,
            "shot" => match values {
                [] => self.reel = None,
                [shot] => {
                    let shot = index(command, *shot, SHOTS.len() as u32, "a shot index in 0..5")?;
                    self.play(shot as usize)?;
                }
                _ => return Err(bad(command, "nothing to stop, or a shot index in 0..5")),
            },
            "stagger" => {
                let [stagger] = arguments(command, values, "a stagger in 0..4")?;
                self.director.stagger =
                    non_negative(command, stagger, "a stagger in 0..4")?.min(4.0);
            }
            "burst" => match values {
                [] => self.burst(1.0),
                [strength] if strength.is_finite() => self.burst(*strength),
                _ => return Err(bad(command, "no arguments or one strength")),
            },
            "speed" => {
                let [speed] = arguments(command, values, "a speed multiplier")?;
                self.world.particles.speed =
                    non_negative(command, speed, "a non-negative speed")?.min(8.0);
            }
            "view" => match values {
                [view] => self.view(
                    index(
                        command,
                        *view,
                        look::VIEWS.len() as u32,
                        "a view index in 0..5",
                    )? as usize,
                    VIEW_FLIGHT_SECONDS,
                ),
                [view, seconds] => self.view(
                    index(
                        command,
                        *view,
                        look::VIEWS.len() as u32,
                        "a view index in 0..5",
                    )? as usize,
                    non_negative(command, *seconds, "non-negative flight seconds")?,
                ),
                _ => return Err(bad(command, "a view index and optional flight seconds")),
            },
            "orbit" => {
                let [yaw, pitch, distance] = arguments(command, values, "yaw, pitch and distance")?;
                let pose = &mut self.rig.orbit.pose;
                pose.yaw = yaw;
                pose.pitch = pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT);
                pose.distance =
                    distance.clamp(self.rig.orbit.min_distance, self.rig.orbit.max_distance);
                self.rig.orbit.apply(&mut self.rig.camera);
            }
            "spin" => {
                let [spin] = arguments(command, values, "an orbit spin in radians per second")?;
                self.rig.orbit.auto_rotate = spin;
            }
            "pointer" => match values {
                [] => self.scripted_pull = None,
                [x, y, strength] => {
                    self.scripted_pull = Some(ScriptedPull {
                        screen: Vec2::new(*x, *y),
                        strength: strength * POINTER_STRENGTH,
                    });
                }
                _ => {
                    return Err(bad(
                        command,
                        "nothing, or x, y in 0..1 and a strength (negative repels)",
                    ));
                }
            },
            "exposure" => {
                let [exposure] = arguments(command, values, "an exposure multiplier")?;
                let exposure = non_negative(command, exposure, "a non-negative exposure")?;
                self.world.post.exposure = exposure;
            }
            "bloom" => {
                let [bloom] = arguments(command, values, "a bloom strength")?;
                let bloom = non_negative(command, bloom, "a non-negative bloom strength")?;
                self.world.post.bloom_strength = bloom;
            }
            "stretch" => {
                let [stretch] = arguments(command, values, "a highlight stretch")?;
                self.world.sky.set_stretch(non_negative(
                    command,
                    stretch,
                    "a non-negative stretch",
                )?);
            }
            "saturation" => {
                let [saturation] = arguments(command, values, "a saturation multiplier")?;
                self.world.post.grade.saturation =
                    non_negative(command, saturation, "a non-negative saturation")?;
            }
            "contrast" => {
                let [contrast] = arguments(command, values, "a contrast multiplier")?;
                self.world.post.grade.contrast =
                    non_negative(command, contrast, "a non-negative contrast")?;
            }
            "smooth" => {
                let [smoothing] = arguments(command, values, "a haze smoothing in 0..0.95")?;
                self.graph.pass_mut(self.passes.splat)?.haze_smoothing =
                    non_negative(command, smoothing, "a haze smoothing in 0..0.95")?.min(0.95);
            }
            "trails" => {
                let [decay] = arguments(command, values, "a trail decay in 0..1")?;
                self.graph.pass_mut(self.passes.splat)?.trail_decay =
                    non_negative(command, decay, "a trail decay in 0..1")?.min(0.99);
            }
            "seed" => {
                let [seed] = arguments(command, values, "a whole seed")?;
                self.world.particles.reseed(index(
                    command,
                    seed,
                    1 << 24,
                    "a whole seed below 2^24",
                )?);
            }
            "reset" => self.world.particles.reseed(self.world.particles.seed()),
            "turbulence" => {
                let [turbulence] = arguments(command, values, "a turbulence multiplier")?;
                self.director.turbulence =
                    non_negative(command, turbulence, "a non-negative turbulence")?;
            }
            "brightness" => {
                let [brightness] = arguments(command, values, "a brightness multiplier")?;
                self.brightness = non_negative(command, brightness, "a non-negative brightness")?;
                self.refresh_sprites()?;
            }
            "size" => {
                let [size] = arguments(command, values, "a sprite size multiplier")?;
                self.size = non_negative(command, size, "a non-negative size")?;
                self.refresh_sprites()?;
            }
            "dust" => {
                let [dust] = arguments(command, values, "a dust absorption")?;
                self.dust = non_negative(command, dust, "a non-negative dust absorption")?;
                self.refresh_sprites()?;
            }
            "stars" => {
                let [brightness] = arguments(command, values, "a star brightness")?;
                self.world.sky.stars[0] =
                    non_negative(command, brightness, "a non-negative star brightness")?;
            }
            _ => {
                return Err(ZenithError::UnknownCommand {
                    scene: Self::NAME,
                    command: command.to_owned(),
                });
            }
        }
        Ok(())
    }

    fn pull(&self, live: Option<(i32, Vec2, f32)>, extent: UVec2) -> Option<Pull> {
        let camera = &self.rig.camera;
        if let Some((_, position, sign)) = live {
            return Some(Pull {
                ray: camera.ray(position, extent),
                strength: sign * POINTER_STRENGTH,
            });
        }
        self.scripted_pull.map(|scripted| Pull {
            ray: camera.ray(scripted.screen * extent.as_vec2(), extent),
            strength: scripted.strength,
        })
    }
}

impl Scene for NebulaScene {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        if let Some(count) = self.pending_count.take() {
            self.world.particles.set_count(cx.gpu, count)?;
            self.refresh_sprites()?;
        }
        let dt = cx.time.dt;
        self.run_reel(dt)?;
        self.keys(cx.input);
        let live = live_pull(cx.input);
        if let Some((id, _, _)) = live {
            let mut orbit_input = cx.input.clone();
            orbit_input.pointer_up(id);
            self.rig.update(&orbit_input, dt);
        } else {
            self.rig.update(cx.input, dt);
        }
        let pull = self.pull(live, cx.output_extent);
        self.director.advance(dt);
        self.world.sky.flash = [0.0, 0.0, 0.0, self.director.flash() * FLASH];
        self.director
            .forces(&mut self.world.particles.forces, pull)?;
        self.world.particles.morph = self.director.morph();
        self.world.particles.advance(dt);
        self.started = true;
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        let (time, scale) = (cx.time, cx.render_scale);
        let rig = &mut self.rig;
        self.graph
            .render(cx, &self.world, |extent| rig.uniform(extent, time, scale))?;
        Ok(())
    }

    fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
        self.run_command(command, arguments)
    }

    fn query(&self, query: &str, values: &mut [f32]) -> Result<usize, ZenithError> {
        let particles = &self.world.particles;
        let morph = self.director.morph();
        let pose = self.rig.orbit.pose;
        Ok(match query {
            "count" => fill(values, &[particles.count() as f32]),
            "shape" => fill(
                values,
                &[morph.from as f32, morph.to as f32, morph.progress],
            ),
            "memory" => fill(values, &[particles.gpu_bytes() as f32 / 1_048_576.0]),
            "time" => fill(
                values,
                &[particles.time() as f32, particles.steps_taken() as f32],
            ),
            "pose" => fill(values, &[pose.yaw, pose.pitch, pose.distance]),
            "shot" => fill(
                values,
                &self
                    .reel
                    .map_or([-1.0, 0.0, 0.0, REEL_SECONDS], |reel| reel.progress()),
            ),
            _ => {
                return Err(ZenithError::UnknownQuery {
                    scene: Self::NAME,
                    query: query.to_owned(),
                });
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use zenith_core::shader;

    use super::*;

    #[test]
    fn simulation_shader_with_nebula_shapes_is_valid_wgsl() {
        shader::check_wgsl(
            "nebula.simulate",
            &zenith_fx::shaders::simulation_parts(SHAPES_SOURCE),
        )
        .unwrap();
    }

    #[test]
    fn sky_shader_is_valid_wgsl() {
        shader::check_wgsl("nebula.sky", &SKY_PARTS).unwrap();
    }
}
