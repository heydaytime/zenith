use std::rc::Rc;

use zenith_core::camera::DEPTH_CLEAR;
use zenith_core::graph::{
    ColorLoad, DepthLoad, Dest, Pass, PassCx, PassError, PassIo, ResizeCx, TargetId,
};
use zenith_core::mesh::{Mesh, Vertex, cube, plane, uv_sphere};
use zenith_core::pipeline::RenderPipeline;
use zenith_core::texture::GpuTexture;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, shader, wgpu};
use zenith_post::VELOCITY_FORMAT;

use crate::props::{bulbs, props};
use crate::world::{self, LabWorld, LightsUniform, SphereInstance};
use crate::{BACKGROUND, SOURCE};

#[derive(Debug)]
pub(crate) struct Geometry {
    sphere: Mesh,
    ground: Mesh,
    cube: Mesh,
    instances: TrackedBuffer,
    previous: TrackedBuffer,
    lights: TrackedBuffer,
    _props: TrackedBuffer,
    _bulbs: TrackedBuffer,
    group: wgpu::BindGroup,
    scene_layout: wgpu::BindGroupLayout,
    ao_layout: wgpu::BindGroupLayout,
    module: wgpu::ShaderModule,
    prop_count: u32,
    bulb_count: u32,
}

impl Geometry {
    pub(crate) fn new(gpu: &Gpu, with_props: bool) -> Rc<Self> {
        let both = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let scene_layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("lab.cinematic"),
                entries: &[
                    shader::storage_entry(0, both, true),
                    shader::uniform_entry(1, wgpu::ShaderStages::FRAGMENT),
                    shader::storage_entry(2, wgpu::ShaderStages::FRAGMENT, true),
                    shader::storage_entry(3, both, true),
                    shader::storage_entry(4, both, true),
                ],
            });
        let ao_layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("lab.ao"),
                entries: &[shader::texture_entry(0, wgpu::ShaderStages::FRAGMENT)],
            });
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let instances = gpu.buffer(
            "lab.instances",
            std::mem::size_of::<[SphereInstance; world::INSTANCES]>() as u64,
            storage,
            MemoryCategory::Buffers,
        );
        let previous = gpu.buffer(
            "lab.previous",
            std::mem::size_of::<[[f32; 4]; world::INSTANCES]>() as u64,
            storage,
            MemoryCategory::Buffers,
        );
        let lights = gpu.uniform_buffer::<LightsUniform>("lab.lights");
        let (prop_data, bulb_data) = if with_props {
            (props(), bulbs())
        } else {
            (Vec::new(), Vec::new())
        };
        let props = gpu.buffer_init(
            "lab.props",
            bytemuck::cast_slice(&padded(&prop_data)),
            wgpu::BufferUsages::STORAGE,
            MemoryCategory::Buffers,
        );
        let bulbs = gpu.buffer_init(
            "lab.bulbs",
            bytemuck::cast_slice(&padded(&bulb_data)),
            wgpu::BufferUsages::STORAGE,
            MemoryCategory::Buffers,
        );
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lab.cinematic"),
            layout: &scene_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: instances.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: lights.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: previous.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: props.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: bulbs.as_entire_binding(),
                },
            ],
        });
        Rc::new(Self {
            sphere: Mesh::upload(gpu, "lab.sphere", &uv_sphere(1.0, 64, 32)),
            ground: Mesh::upload(gpu, "lab.ground", &plane(120.0, 1)),
            cube: Mesh::upload(gpu, "lab.cube", &cube(1.0)),
            instances,
            previous,
            lights,
            _props: props,
            _bulbs: bulbs,
            group,
            scene_layout,
            ao_layout,
            module: shader::module(
                gpu,
                "lab",
                &[shader::GLOBALS, shader::FULLSCREEN, shader::MATH, SOURCE],
            ),
            prop_count: prop_data.len() as u32,
            bulb_count: bulb_data.len() as u32,
        })
    }

    fn draw(
        &self,
        raster: &mut zenith_core::graph::Raster<'_>,
        pipelines: &[RenderPipeline; 4],
    ) -> Result<(), PassError> {
        let [ground, sphere, prop, bulb] = pipelines;
        raster.set_bind_group(1, &self.group, &[]);
        raster.set_pipeline(sphere.get()?);
        self.sphere.bind(raster);
        raster.draw_indexed(0..self.sphere.index_count, 0, 0..world::INSTANCES as u32);
        if self.prop_count > 0 {
            raster.set_pipeline(prop.get()?);
            self.cube.bind(raster);
            raster.draw_indexed(0..self.cube.index_count, 0, 0..self.prop_count);
        }
        if self.bulb_count > 0 {
            raster.set_pipeline(bulb.get()?);
            self.sphere.bind(raster);
            raster.draw_indexed(0..self.sphere.index_count, 0, 0..self.bulb_count);
        }
        raster.set_pipeline(ground.get()?);
        self.ground.bind(raster);
        raster.draw_indexed(0..self.ground.index_count, 0, 0..1);
        Ok(())
    }
}

fn padded<T: Copy + Default>(items: &[T]) -> Vec<T> {
    if items.is_empty() {
        vec![T::default()]
    } else {
        items.to_vec()
    }
}

struct Spec<'a> {
    label: &'a str,
    vertex: &'a str,
    fragment: Option<&'a str>,
    mesh: bool,
    color: Option<wgpu::TextureFormat>,
    samples: u32,
    depth: wgpu::DepthStencilState,
}

fn pipeline(
    gpu: &Gpu,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    spec: &Spec<'_>,
) -> RenderPipeline {
    let targets = [spec.color.map(|format| wgpu::ColorTargetState {
        format,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    })];
    gpu.render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(spec.label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(spec.vertex),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: if spec.mesh { &Vertex::BUFFERS } else { &[] },
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: spec.mesh.then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(spec.depth.clone()),
        multisample: wgpu::MultisampleState {
            count: spec.samples,
            ..Default::default()
        },
        fragment: spec.fragment.map(|entry| wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: if spec.color.is_some() { &targets } else { &[] },
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[derive(Debug)]
pub(crate) struct LabPrepass {
    geometry: Rc<Geometry>,
    depth: TargetId,
    velocity: Option<TargetId>,
    pipelines: [RenderPipeline; 4],
}

impl LabPrepass {
    pub(crate) fn new(
        gpu: &Gpu,
        geometry: Rc<Geometry>,
        depth: TargetId,
        velocity: Option<TargetId>,
        samples: u32,
    ) -> Self {
        let layout = shader::pipeline_layout(gpu, "lab.prepass", &[&geometry.scene_layout]);
        let color = velocity.map(|_| VELOCITY_FORMAT);
        let build = |label, vertex, fragment| {
            pipeline(
                gpu,
                &layout,
                &geometry.module,
                &Spec {
                    label,
                    vertex,
                    fragment: color.map(|_| fragment),
                    mesh: true,
                    color,
                    samples,
                    depth: shader::reverse_z_depth(true),
                },
            )
        };
        let pipelines = [
            build("lab.prepass.ground", "vs_ground", "fs_motion_static"),
            build("lab.prepass.spheres", "vs_sphere", "fs_motion_sphere"),
            build("lab.prepass.props", "vs_prop", "fs_motion_static"),
            build("lab.prepass.bulbs", "vs_bulb", "fs_motion_static"),
        ];
        Self {
            geometry,
            depth,
            velocity,
            pipelines,
        }
    }
}

impl Pass<LabWorld> for LabPrepass {
    fn name(&self) -> &'static str {
        "lab.prepass"
    }

    fn declare(&self, io: &mut PassIo) {
        io.depth(self.depth, DepthLoad::Clear(DEPTH_CLEAR));
        if let Some(velocity) = self.velocity {
            io.color(velocity, ColorLoad::Clear(wgpu::Color::TRANSPARENT));
        }
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &LabWorld) -> Result<(), PassError> {
        let queue = &cx.gpu.queue;
        let geometry = &self.geometry;
        queue.write_buffer(&geometry.instances, 0, bytemuck::cast_slice(&world.spheres));
        queue.write_buffer(&geometry.previous, 0, bytemuck::cast_slice(&world.previous));
        queue.write_buffer(&geometry.lights, 0, bytemuck::bytes_of(&world.lights));
        let raster = cx.raster()?;
        geometry.draw(raster, &self.pipelines)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LitTargets {
    pub color: TargetId,
    pub msaa: Option<TargetId>,
    pub depth: TargetId,
    pub ao: Option<TargetId>,
}

#[derive(Debug)]
pub(crate) struct LabLit {
    geometry: Rc<Geometry>,
    targets: LitTargets,
    white: GpuTexture,
    ao_group: Option<wgpu::BindGroup>,
    sky: RenderPipeline,
    pipelines: [RenderPipeline; 4],
}

impl LabLit {
    pub(crate) fn new(
        gpu: &Gpu,
        geometry: Rc<Geometry>,
        targets: LitTargets,
        samples: u32,
    ) -> Self {
        let layout = shader::pipeline_layout(
            gpu,
            "lab.lit",
            &[&geometry.scene_layout, &geometry.ao_layout],
        );
        let hdr = Some(gpu.msaa_hdr_format());
        let equal = wgpu::DepthStencilState {
            depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
            ..shader::reverse_z_depth(false)
        };
        let build = |label, vertex, fragment, mesh, depth: &wgpu::DepthStencilState| {
            pipeline(
                gpu,
                &layout,
                &geometry.module,
                &Spec {
                    label,
                    vertex,
                    fragment: Some(fragment),
                    mesh,
                    color: hdr,
                    samples,
                    depth: depth.clone(),
                },
            )
        };
        let sky = build(
            "lab.lit.sky",
            shader::FULLSCREEN_ENTRY,
            "fs_sky",
            false,
            &shader::background_depth(),
        );
        let pipelines = [
            build("lab.lit.ground", "vs_ground", "fs_ground_lit", true, &equal),
            build(
                "lab.lit.spheres",
                "vs_sphere",
                "fs_sphere_lit",
                true,
                &equal,
            ),
            build("lab.lit.props", "vs_prop", "fs_prop_lit", true, &equal),
            build("lab.lit.bulbs", "vs_bulb", "fs_bulb", true, &equal),
        ];
        Self {
            white: GpuTexture::solid(
                gpu,
                "lab.ao.white",
                wgpu::TextureFormat::Rgba8Unorm,
                [255; 4],
            ),
            geometry,
            targets,
            ao_group: None,
            sky,
            pipelines,
        }
    }
}

impl Pass<LabWorld> for LabLit {
    fn name(&self) -> &'static str {
        "lab.scene"
    }

    fn declare(&self, io: &mut PassIo) {
        let LitTargets {
            color,
            msaa,
            depth,
            ao,
        } = self.targets;
        match msaa {
            Some(msaa) => io.color_resolved(
                msaa,
                Dest::Target { id: color, mip: 0 },
                ColorLoad::Clear(BACKGROUND),
            ),
            None => io.color(color, ColorLoad::Clear(BACKGROUND)),
        }
        .depth_read_only(depth);
        if let Some(ao) = ao {
            io.sample(ao);
        }
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let view = match self.targets.ao {
            Some(ao) => cx.view(ao)?,
            None => &self.white.view,
        };
        self.ao_group = Some(cx.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lab.ao"),
            layout: &self.geometry.ao_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            }],
        }));
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &LabWorld) -> Result<(), PassError> {
        let Some(ao_group) = &self.ao_group else {
            return Err(cx.fail("executed before resize built the AO bind group"));
        };
        let raster = cx.raster()?;
        raster.set_bind_group(1, &self.geometry.group, &[]);
        raster.set_bind_group(2, ao_group, &[]);
        self.geometry.draw(raster, &self.pipelines)?;
        raster.set_pipeline(self.sky.get()?);
        raster.fullscreen();
        Ok(())
    }
}
