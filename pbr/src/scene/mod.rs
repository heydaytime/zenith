mod environment;
mod geometry;
mod resources;

pub use environment::{
    CUBE_FORMAT, DFG_SIZE, EnvironmentMaps, SH_MIP_SIZE, SOURCE_FORMAT, SPECULAR_MIPS, SourceImage,
    cube_view, layers_view,
};
pub use geometry::{
    Batch, BatchId, CAMERA_VIEW, GpuInstance, Instance, MaterialId, MeshId, MeshRecord, VIEWS,
};

use zenith_core::assets::AssetServer;
use zenith_core::camera::Camera;
use zenith_core::glam::{Affine3A, UVec2, Vec3};
use zenith_core::mesh::MeshData;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer, TrackedTexture};
use zenith_core::{Gpu, wgpu};

use crate::cascades::{CASCADES, CameraView, Cascade, ShadowSettings, fit};
use crate::clusters::{CLUSTERS, ClusterDepth, GRID, PointLight, words_for};
use crate::cull::Frustum;
use crate::error::PbrError;
use crate::hdr::HdrImage;
use crate::layouts::{PbrLayouts, entry};
use crate::material::{GpuMaterial, MaterialDesc, Variant};
use geometry::{Geometry, GeometryLimits};
use resources::ShadowResources;

pub const CASCADE_STRIDE: u64 = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PbrConfig {
    pub max_instances: u32,
    pub max_lights: u32,
    pub max_materials: u32,
    pub max_batches: u32,
    pub max_groups: u32,
    pub vertex_capacity: u32,
    pub index_capacity: u32,
    pub shadow_map_size: u32,
    pub environment_size: u32,
}

impl Default for PbrConfig {
    fn default() -> Self {
        Self {
            max_instances: 32_768,
            max_lights: 1024,
            max_materials: 256,
            max_batches: 256,
            max_groups: 64,
            vertex_capacity: 1 << 19,
            index_capacity: 1 << 21,
            shadow_map_size: 2048,
            environment_size: 512,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    pub direction: Vec3,
    pub color: Vec3,
    pub illuminance: f32,
    pub shadows: bool,
}

impl Default for Sun {
    fn default() -> Self {
        Self {
            direction: Vec3::new(0.3, 0.8, 0.4).normalize(),
            color: Vec3::ONE,
            illuminance: 3.0,
            shadows: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvironmentLighting {
    pub diffuse: f32,
    pub specular: f32,
    pub sky: f32,
    pub rotation: f32,
    pub sky_blur: f32,
}

impl Default for EnvironmentLighting {
    fn default() -> Self {
        Self {
            diffuse: 1.0,
            specular: 1.0,
            sky: 1.0,
            rotation: 0.0,
            sky_blur: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub color: Vec3,
    pub density: f32,
    pub height_falloff: f32,
    pub height: f32,
    pub max_opacity: f32,
    pub start: f32,
    pub scatter: f32,
    pub scatter_power: f32,
    pub sky: f32,
}

impl Default for Fog {
    fn default() -> Self {
        Self {
            color: Vec3::splat(0.02),
            density: 0.0,
            height_falloff: 0.2,
            height: 0.0,
            max_opacity: 1.0,
            start: 0.0,
            scatter: 0.2,
            scatter_power: 6.0,
            sky: 1.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ShadingUniform {
    sun_direction: [f32; 4],
    sun_color: [f32; 4],
    cascades: [[f32; 16]; CASCADES],
    splits: [f32; 4],
    texels: [f32; 4],
    shadow: [f32; 4],
    environment: [f32; 4],
    rotation: [f32; 4],
    fog_color: [f32; 4],
    fog_params: [f32; 4],
    cluster_depth: [f32; 4],
    grid: [u32; 4],
    counts: [u32; 4],
    atmosphere: [f32; 4],
}

#[derive(Debug)]
pub(crate) struct MaterialSlot {
    desc: MaterialDesc,
    sampler: wgpu::Sampler,
    pub(crate) variant: Variant,
    pub(crate) group: Option<wgpu::BindGroup>,
}

#[derive(Debug)]
pub struct PbrScene {
    pub sun: Sun,
    pub environment: EnvironmentLighting,
    pub fog: Fog,
    pub shadows: ShadowSettings,
    pub cluster_depth: ClusterDepth,
    pub lights: Vec<PointLight>,
    config: PbrConfig,
    pub(crate) layouts: PbrLayouts,
    pub(crate) geometry: Geometry,
    pub(crate) materials: Vec<MaterialSlot>,
    material_buffer: TrackedBuffer,
    assets_revision: Option<u64>,
    pub(crate) maps: EnvironmentMaps,
    pub(crate) light_buffer: TrackedBuffer,
    pub(crate) cluster_masks: TrackedBuffer,
    pub(crate) shading_buffer: TrackedBuffer,
    pub(crate) shadow: ShadowResources,
    cascades: [Cascade; CASCADES],
    frusta: [Frustum; VIEWS],
    pub(crate) geometry_group: wgpu::BindGroup,
    pub(crate) lighting: LightingBindings,
    pub(crate) lighting_group: wgpu::BindGroup,
    _unoccluded: TrackedTexture,
}

#[derive(Clone, Debug)]
pub(crate) struct LightingBindings {
    layout: wgpu::BindGroupLayout,
    shading: wgpu::Buffer,
    lights: wgpu::Buffer,
    cluster_masks: wgpu::Buffer,
    shadow_view: wgpu::TextureView,
    shadow_sampler: wgpu::Sampler,
    specular: wgpu::TextureView,
    radiance: wgpu::TextureView,
    dfg: wgpu::TextureView,
    sh: wgpu::Buffer,
}

impl LightingBindings {
    pub(crate) fn group(&self, gpu: &Gpu, occlusion: &wgpu::TextureView) -> wgpu::BindGroup {
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pbr.lighting"),
            layout: &self.layout,
            entries: &[
                entry(0, self.shading.as_entire_binding()),
                entry(1, self.lights.as_entire_binding()),
                entry(2, self.cluster_masks.as_entire_binding()),
                entry(3, wgpu::BindingResource::TextureView(&self.shadow_view)),
                entry(4, wgpu::BindingResource::Sampler(&self.shadow_sampler)),
                entry(5, wgpu::BindingResource::TextureView(&self.specular)),
                entry(6, wgpu::BindingResource::TextureView(&self.radiance)),
                entry(7, wgpu::BindingResource::TextureView(&self.dfg)),
                entry(8, self.sh.as_entire_binding()),
                entry(9, wgpu::BindingResource::TextureView(occlusion)),
            ],
        })
    }
}

fn unoccluded(gpu: &Gpu) -> TrackedTexture {
    let texture = gpu.texture(
        &wgpu::TextureDescriptor {
            label: Some("pbr.unoccluded"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        MemoryCategory::Textures,
    );
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &[u8::MAX],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(1),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    texture
}

pub trait PbrWorld: 'static {
    fn pbr(&self) -> &PbrScene;
}

impl PbrWorld for PbrScene {
    fn pbr(&self) -> &PbrScene {
        self
    }
}

impl PbrScene {
    pub fn new(gpu: &Gpu, config: PbrConfig) -> Self {
        let layouts = PbrLayouts::new(gpu);
        let geometry = Geometry::new(
            gpu,
            GeometryLimits {
                vertices: config.vertex_capacity,
                indices: config.index_capacity,
                instances: config.max_instances,
                batches: config.max_batches,
                groups: config.max_groups,
            },
        );
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let material_buffer = gpu.buffer(
            "pbr.materials",
            u64::from(config.max_materials.max(1)) * size_of::<GpuMaterial>() as u64,
            storage,
            MemoryCategory::Buffers,
        );
        let light_buffer = gpu.buffer(
            "pbr.lights",
            u64::from(config.max_lights.max(1)) * size_of::<PointLight>() as u64,
            storage,
            MemoryCategory::Buffers,
        );
        let cluster_masks = gpu.buffer(
            "pbr.cluster_masks",
            u64::from(CLUSTERS * words_for(config.max_lights)) * 4,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            MemoryCategory::Buffers,
        );
        let shading_buffer = gpu.uniform_buffer::<ShadingUniform>("pbr.shading");
        let maps = EnvironmentMaps::new(gpu, config.environment_size);
        let shadow = ShadowResources::new(gpu, &layouts, config.shadow_map_size);
        let geometry_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pbr.geometry"),
            layout: &layouts.geometry,
            entries: &[
                entry(0, geometry.instance_buffer.as_entire_binding()),
                entry(1, geometry.visible_buffer.as_entire_binding()),
                entry(2, geometry.group_buffer.as_entire_binding()),
                entry(3, material_buffer.as_entire_binding()),
                entry(4, geometry.previous_buffer.as_entire_binding()),
            ],
        });
        let lighting = LightingBindings {
            layout: layouts.lighting.clone(),
            shading: (*shading_buffer).clone(),
            lights: (*light_buffer).clone(),
            cluster_masks: (*cluster_masks).clone(),
            shadow_view: shadow.array_view.clone(),
            shadow_sampler: shadow.sampler.clone(),
            specular: maps.specular_cube.clone(),
            radiance: maps.radiance_cube.clone(),
            dfg: maps.dfg_view.clone(),
            sh: (*maps.sh).clone(),
        };
        let unoccluded = unoccluded(gpu);
        let lighting_group = lighting.group(
            gpu,
            &unoccluded.create_view(&wgpu::TextureViewDescriptor::default()),
        );
        let shadows = ShadowSettings {
            map_size: config.shadow_map_size,
            ..ShadowSettings::default()
        };
        Self {
            sun: Sun::default(),
            environment: EnvironmentLighting::default(),
            fog: Fog::default(),
            shadows,
            cluster_depth: ClusterDepth::default(),
            lights: Vec::with_capacity(config.max_lights as usize),
            config,
            layouts,
            geometry,
            materials: Vec::with_capacity(config.max_materials as usize),
            material_buffer,
            assets_revision: None,
            maps,
            light_buffer,
            cluster_masks,
            shading_buffer,
            shadow,
            cascades: [Cascade::default(); CASCADES],
            frusta: [Frustum::from_view_proj(&zenith_core::glam::Mat4::IDENTITY); VIEWS],
            geometry_group,
            lighting,
            lighting_group,
            _unoccluded: unoccluded,
        }
    }

    pub fn config(&self) -> &PbrConfig {
        &self.config
    }

    pub fn add_mesh(&mut self, gpu: &Gpu, mesh: &MeshData) -> Result<MeshId, PbrError> {
        self.geometry.add_mesh(gpu, mesh)
    }

    pub fn mesh(&self, mesh: MeshId) -> &MeshRecord {
        &self.geometry.meshes[mesh.0 as usize]
    }

    pub fn add_material(&mut self, gpu: &Gpu, desc: MaterialDesc) -> Result<MaterialId, PbrError> {
        if self.materials.len() as u32 >= self.config.max_materials {
            return Err(PbrError::TooMany {
                what: "materials",
                max: self.config.max_materials,
            });
        }
        let index = self.materials.len() as u64;
        gpu.queue.write_buffer(
            &self.material_buffer,
            index * size_of::<GpuMaterial>() as u64,
            bytemuck::bytes_of(&desc.gpu()),
        );
        self.materials.push(MaterialSlot {
            sampler: desc.sampling.sampler(&gpu.device),
            variant: Variant::of(&desc),
            desc,
            group: None,
        });
        Ok(MaterialId(index as u32))
    }

    pub fn add_batch(
        &mut self,
        mesh: MeshId,
        material: MaterialId,
        capacity: u32,
        shadows: bool,
    ) -> Result<BatchId, PbrError> {
        let materials = &self.materials;
        self.geometry
            .add_batch(mesh, material, capacity, shadows, &|id| {
                materials[id.0 as usize].variant.index() as u32
            })
    }

    pub fn push_instance(&mut self, batch: BatchId, instance: &Instance) -> Result<u32, PbrError> {
        self.geometry.push(batch, instance)
    }

    pub fn set_instance(
        &mut self,
        batch: BatchId,
        index: u32,
        instance: &Instance,
    ) -> Result<(), PbrError> {
        self.geometry.set(batch, index, instance)
    }

    pub fn truncate_batch(&mut self, batch: BatchId, count: u32) {
        self.geometry.truncate(batch, count);
    }

    pub fn batch(&self, batch: BatchId) -> &Batch {
        &self.geometry.batches[batch.0 as usize]
    }

    pub fn set_group(&mut self, group: u16, transform: Affine3A) -> Result<(), PbrError> {
        self.geometry.set_group(group, transform)
    }

    pub fn load_environment(&mut self, assets: &mut AssetServer, path: &str) {
        self.maps.load(assets, path);
    }

    pub fn set_environment(&mut self, gpu: &Gpu, image: &HdrImage) {
        self.maps.set(gpu, image);
    }

    pub fn environment_maps(&self) -> &EnvironmentMaps {
        &self.maps
    }

    pub fn cluster_masks(&self) -> &wgpu::Buffer {
        &self.cluster_masks
    }

    pub fn cascades(&self) -> &[Cascade; CASCADES] {
        &self.cascades
    }

    pub fn instance_count(&self) -> u32 {
        self.geometry.instance_count()
    }

    pub fn visible_count(&self, view: usize) -> u32 {
        self.geometry.visible_count(view)
    }

    fn sync_materials(&mut self, gpu: &Gpu, assets: &AssetServer) {
        let revision = assets.revision();
        let stale = self.assets_revision != Some(revision);
        self.assets_revision = Some(revision);
        for slot in &mut self.materials {
            if slot.group.is_some() && !stale {
                continue;
            }
            let views = slot.desc.textures.views(assets);
            let mut entries: [wgpu::BindGroupEntry<'_>; 6] = std::array::from_fn(|binding| {
                entry(
                    binding as u32,
                    wgpu::BindingResource::Sampler(&slot.sampler),
                )
            });
            for (binding, view) in views.into_iter().enumerate() {
                entries[binding] = entry(binding as u32, wgpu::BindingResource::TextureView(view));
            }
            slot.group = Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("pbr.material"),
                layout: &self.layouts.material,
                entries: &entries,
            }));
        }
    }

    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        assets: &AssetServer,
        camera: &Camera,
        extent: UVec2,
    ) -> Result<(), PbrError> {
        if self.lights.len() > self.config.max_lights as usize {
            return Err(PbrError::TooManyLights {
                count: self.lights.len(),
                max: self.config.max_lights,
            });
        }
        self.maps.advance(gpu, assets)?;
        self.sync_materials(gpu, assets);
        let size = extent.max(UVec2::ONE).as_vec2();
        let view = CameraView {
            position: camera.position,
            rotation: camera.rotation,
            fov_y: camera.fov_y,
            aspect: size.x / size.y,
        };
        self.shadows.map_size = self.config.shadow_map_size;
        self.cascades = fit(&view, self.sun.direction, &self.shadows);
        self.frusta[CAMERA_VIEW] =
            Frustum::from_view_proj(&(camera.projection(extent) * camera.view()));
        for (index, cascade) in self.cascades.iter().enumerate() {
            self.frusta[1 + index] = Frustum::shadow_volume(&cascade.view_proj);
        }
        self.geometry.cull(&self.frusta);
        self.geometry.upload(gpu);
        if !self.lights.is_empty() {
            gpu.queue
                .write_buffer(&self.light_buffer, 0, bytemuck::cast_slice(&self.lights));
        }
        for (index, cascade) in self.cascades.iter().enumerate() {
            gpu.queue.write_buffer(
                &self.shadow.cascade_buffer,
                index as u64 * CASCADE_STRIDE,
                bytemuck::bytes_of(&cascade.view_proj.to_cols_array()),
            );
        }
        gpu.queue.write_buffer(
            &self.shading_buffer,
            0,
            bytemuck::bytes_of(&self.shading_uniform()),
        );
        Ok(())
    }

    fn shading_uniform(&self) -> ShadingUniform {
        let sun = self.sun;
        let (scale, bias) = self.cluster_depth.scale_bias();
        let (sin, cos) = self.environment.rotation.sin_cos();
        let radiance = sun.color * sun.illuminance;
        let fog = self.fog;
        ShadingUniform {
            sun_direction: sun
                .direction
                .normalize()
                .extend(if sun.shadows { 1.0 } else { 0.0 })
                .to_array(),
            sun_color: radiance.extend(0.0).to_array(),
            cascades: self
                .cascades
                .map(|cascade| cascade.view_proj.to_cols_array()),
            splits: self.cascades.map(|cascade| cascade.far),
            texels: self.cascades.map(|cascade| cascade.texel),
            shadow: [
                self.config.shadow_map_size as f32,
                1.0 / self.config.shadow_map_size as f32,
                self.shadows.softness,
                self.shadows.blend,
            ],
            environment: [
                self.environment.diffuse,
                self.environment.specular,
                self.environment.sky,
                (self.maps.specular_mips() - 1) as f32,
            ],
            rotation: [cos, sin, self.environment.sky_blur, 0.0],
            fog_color: fog.color.extend(fog.density).to_array(),
            fog_params: [fog.height_falloff, fog.height, fog.max_opacity, fog.start],
            cluster_depth: [scale, bias, self.cluster_depth.near, self.cluster_depth.far],
            grid: [GRID[0], GRID[1], GRID[2], words_for(self.config.max_lights)],
            counts: [self.lights.len() as u32, 0, 0, 0],
            atmosphere: [fog.scatter, fog.scatter_power.max(1.0), fog.sky, 0.0],
        }
    }
}
