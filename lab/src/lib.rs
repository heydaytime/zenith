mod cinematic;
mod config;
mod graphs;
mod props;
mod world;

pub use config::{Effect, Effects, LabPost};
pub use props::Prop;
pub use world::{LabWorld, LightsUniform, SphereInstance};

use zenith_core::camera::{Camera, CameraRig, DEPTH_CLEAR, OrbitController, OrbitPose};
use zenith_core::glam::{Vec2, Vec3};
use zenith_core::graph::{
    ColorLoad, DepthLoad, Dest, Graph, Pass, PassCx, PassError, PassIo, TargetId,
};
use zenith_core::mesh::{Mesh, Vertex, plane, uv_sphere};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::scene::{RenderCx, Scene, SceneInit, UpdateCx};
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, ZenithError, shader, wgpu};

use config::{Applied, CameraCommand};

pub(crate) const SOURCE: &str = include_str!("lab.wgsl");
const SAMPLES: u32 = 4;
pub(crate) const BACKGROUND: wgpu::Color = wgpu::Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};

#[derive(Debug)]
pub(crate) struct LabPass {
    color: TargetId,
    msaa: TargetId,
    depth: TargetId,
    sphere: Mesh,
    ground: Mesh,
    instances: TrackedBuffer,
    lights: TrackedBuffer,
    group: wgpu::BindGroup,
    sphere_pipeline: RenderPipeline,
    ground_pipeline: RenderPipeline,
    sky_pipeline: RenderPipeline,
}

impl LabPass {
    pub(crate) fn new(gpu: &Gpu, color: TargetId, msaa: TargetId, depth: TargetId) -> Self {
        let visibility = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("lab"),
                entries: &[
                    shader::storage_entry(0, visibility, true),
                    shader::uniform_entry(1, wgpu::ShaderStages::FRAGMENT),
                ],
            });
        let instances = gpu.buffer(
            "lab.instances",
            std::mem::size_of::<[SphereInstance; world::INSTANCES]>() as u64,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            MemoryCategory::Buffers,
        );
        let lights = gpu.uniform_buffer::<LightsUniform>("lab.lights");
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lab"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: instances.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: lights.as_entire_binding(),
                },
            ],
        });
        let pipeline_layout = shader::pipeline_layout(gpu, "lab", &[&layout]);
        let module = shader::module(
            gpu,
            "lab",
            &[shader::GLOBALS, shader::FULLSCREEN, shader::MATH, SOURCE],
        );
        let pipeline = |label, vertex_entry, fragment_entry, background: bool| {
            shader::mesh_pipeline(
                gpu,
                &shader::MeshPipeline {
                    label,
                    layout: &pipeline_layout,
                    module: &module,
                    vertex_entry,
                    fragment_entry,
                    buffers: if background { &[] } else { &Vertex::BUFFERS },
                    format: gpu.msaa_hdr_format(),
                    samples: SAMPLES,
                    depth: Some(if background {
                        shader::background_depth()
                    } else {
                        shader::reverse_z_depth(true)
                    }),
                    cull: (!background).then_some(wgpu::Face::Back),
                    blend: None,
                },
            )
        };
        Self {
            color,
            msaa,
            depth,
            sphere: Mesh::upload(gpu, "lab.sphere", &uv_sphere(1.0, 64, 32)),
            ground: Mesh::upload(gpu, "lab.ground", &plane(120.0, 1)),
            sphere_pipeline: pipeline("lab.spheres", "vs_sphere", "fs_sphere", false),
            ground_pipeline: pipeline("lab.ground", "vs_ground", "fs_ground", false),
            sky_pipeline: pipeline("lab.sky", shader::FULLSCREEN_ENTRY, "fs_sky", true),
            instances,
            lights,
            group,
        }
    }
}

impl Pass<LabWorld> for LabPass {
    fn name(&self) -> &'static str {
        "lab.scene"
    }

    fn declare(&self, io: &mut PassIo) {
        io.color_resolved(
            self.msaa,
            Dest::Target {
                id: self.color,
                mip: 0,
            },
            ColorLoad::Clear(BACKGROUND),
        )
        .depth(self.depth, DepthLoad::Clear(DEPTH_CLEAR));
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &LabWorld) -> Result<(), PassError> {
        let queue = &cx.gpu.queue;
        queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&world.spheres));
        queue.write_buffer(&self.lights, 0, bytemuck::bytes_of(&world.lights));
        let raster = cx.raster()?;
        raster.set_bind_group(1, &self.group, &[]);
        raster.set_pipeline(self.sphere_pipeline.get()?);
        self.sphere.bind(raster);
        raster.draw_indexed(0..self.sphere.index_count, 0, 0..world::INSTANCES as u32);
        raster.set_pipeline(self.ground_pipeline.get()?);
        self.ground.bind(raster);
        raster.draw_indexed(0..self.ground.index_count, 0, 0..1);
        raster.set_pipeline(self.sky_pipeline.get()?);
        raster.fullscreen();
        Ok(())
    }
}

#[derive(Debug)]
pub struct LabScene {
    graph: Graph<LabWorld>,
    world: LabWorld,
    rig: CameraRig,
    effects: Effects,
    drawn: Effects,
    rebuild: bool,
    next: Option<(Graph<LabWorld>, Effects)>,
    scale: Option<f32>,
    sweep: Option<(f32, f32)>,
}

impl LabScene {
    pub const NAME: &'static str = "lab";

    pub fn new(init: &mut SceneInit<'_>) -> Result<Self, ZenithError> {
        let mut orbit = OrbitController::new(OrbitPose {
            target: Vec3::new(0.0, 0.1, 0.4),
            distance: 8.6,
            yaw: 0.5,
            pitch: 0.36,
        });
        orbit.min_distance = 2.0;
        orbit.max_distance = 40.0;
        orbit.auto_rotate = 0.06;
        let camera = Camera {
            fov_y: 45.0_f32.to_radians(),
            near: 0.05,
            ..Camera::default()
        };
        Ok(Self {
            graph: graphs::default_graph(init.gpu, init.output_format),
            world: LabWorld::default(),
            rig: CameraRig::new(camera, orbit),
            effects: Effects::default(),
            drawn: Effects::default(),
            rebuild: false,
            next: None,
            scale: None,
            sweep: None,
        })
    }

    pub fn graph(&self) -> &Graph<LabWorld> {
        &self.graph
    }

    pub fn effects(&self) -> Effects {
        self.effects
    }

    fn camera(&mut self, command: CameraCommand) {
        let orbit = &mut self.rig.orbit;
        if let Some(speed) = command.orbit {
            orbit.auto_rotate = speed;
        }
        if let Some((yaw, pitch, distance)) = command.pose {
            orbit.pose.yaw = yaw;
            orbit.pose.pitch = pitch;
            orbit.pose.distance = distance;
        }
        if let Some(period) = command.sweep {
            self.sweep = (period > 0.0).then_some((period, orbit.pose.yaw));
            orbit.auto_rotate = 0.0;
        }
    }
}

impl Scene for LabScene {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        if self.rebuild {
            let format = self.graph.output_format();
            let graph = if self.effects.is_default() {
                graphs::default_graph(cx.gpu, format)
            } else {
                graphs::cinematic_graph(cx.gpu, format, self.effects)?
            };
            self.next = Some((graph, self.effects));
            self.rebuild = false;
        }
        if cx.gpu.compiling() == 0
            && let Some((graph, effects)) = self.next.take()
        {
            self.graph = graph;
            self.drawn = effects;
        }
        if let Some((period, base)) = self.sweep {
            let phase = (cx.time.seconds as f32 / period * std::f32::consts::TAU).cos();
            self.rig.orbit.pose.yaw = base + std::f32::consts::PI * (0.5 - 0.5 * phase);
        }
        self.rig.update(cx.input, cx.time.dt);
        self.world.animate(cx.time.seconds);
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        if let Some(scale) = self.scale {
            cx.render_scale = scale;
        }
        let (time, scale) = (cx.time, cx.render_scale);
        self.rig.camera.jitter_px = if self.drawn.has(Effect::Taa) {
            zenith_post::jitter(time.index, scale)
        } else {
            Vec2::ZERO
        };
        let rig = &mut self.rig;
        self.graph
            .render(cx, &self.world, |extent| rig.uniform(extent, time, scale))?;
        Ok(())
    }

    fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
        match config::apply(&mut self.effects, &mut self.world.post, command, arguments)? {
            Some(Applied::Effects) => self.rebuild = true,
            Some(Applied::Settings) => {}
            Some(Applied::Camera(camera)) => self.camera(camera),
            Some(Applied::Scale(scale)) => self.scale = scale,
            None => {
                return Err(ZenithError::UnknownCommand {
                    scene: Self::NAME,
                    command: command.to_owned(),
                });
            }
        }
        Ok(())
    }

    fn query(&self, query: &str, values: &mut [f32]) -> Result<usize, ZenithError> {
        let answer = match query {
            "effects" => self.effects.bits() as f32,
            "samples" => self.effects.samples() as f32,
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

    #[test]
    fn lab_shader_is_valid_wgsl() {
        shader::check_wgsl(
            "lab",
            &[shader::GLOBALS, shader::FULLSCREEN, shader::MATH, SOURCE],
        )
        .unwrap();
    }
}
