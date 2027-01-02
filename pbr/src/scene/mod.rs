mod bends;
mod environment;
mod geometry;
mod morphs;
#[cfg(not(target_arch = "wasm32"))]
mod rays;
mod resources;
mod skins;

pub use environment::{
    CUBE_FORMAT, DFG_SIZE, EnvironmentMaps, SH_MIP_SIZE, SOURCE_FORMAT, SPECULAR_MIPS, SourceImage,
    cube_view, layers_view,
};
pub use geometry::{
    Batch, BatchId, CAMERA_VIEW, GpuInstance, Instance, MaterialId, MeshId, MeshRecord, VIEWS,
};

pub use bends::{BEND_ROWS, BendId};
pub(crate) use morphs::Morphed;
pub use morphs::{MorphId, MorphTarget};
pub use skins::{Influence, JointsId, SkinId};

use zenith_core::assets::AssetServer;
#[cfg(not(target_arch = "wasm32"))]
use zenith_core::assets::Fallback;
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
use crate::lamps::{GpuLamp, Lamp, MAX_LAMPS, fit_texture};
use crate::layouts::{PbrLayouts, entry};
use crate::material::{GpuMaterial, Hand, MaterialDesc, ProgramId, Variant};
use crate::pack::Sphere;
use geometry::{Geometry, GeometryLimits};
use resources::ShadowResources;
use skins::Skins;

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
    pub max_skinned_vertices: u32,
    pub max_joints: u32,
    pub max_program_rows: u32,
    pub trace: bool,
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
            max_skinned_vertices: 0,
            max_joints: 0,
            max_program_rows: 0,
            trace: false,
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
    pub backdrop: Option<Vec3>,
}

impl Default for EnvironmentLighting {
    fn default() -> Self {
        Self {
            diffuse: 1.0,
            specular: 1.0,
            sky: 1.0,
            rotation: 0.0,
            sky_blur: 0.0,
            backdrop: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tracing {
    pub sun_radius: f32,
    pub bounce: bool,
    pub brightest: f32,
    pub roughest_mirror: f32,
}

impl Default for Tracing {
    fn default() -> Self {
        Self {
            sun_radius: 0.004_65,
            bounce: true,
            brightest: 16.0,
            roughest_mirror: 0.6,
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
    trace: [f32; 4],
    backdrop: [f32; 4],
}

#[derive(Debug)]
pub(crate) struct MaterialSlot {
    desc: MaterialDesc,
    sampler: wgpu::Sampler,
    pub(crate) variant: Variant,
    pub(crate) group: Option<wgpu::BindGroup>,
    row: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct MaterialLook {
    pub program: usize,
    pub coated: bool,
    pub variant: Variant,
    pub layer: Layer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Layer {
    #[default]
    Solid,
    Tint,
    Shine,
}

impl MaterialLook {
    fn order(self) -> u32 {
        let finish = 2 * self.program + usize::from(self.coated);
        (finish * Variant::COUNT + self.variant.index()) as u32
    }
}

impl MaterialSlot {
    pub(crate) fn is_glass(&self) -> bool {
        self.desc.glass.is_some()
    }

    pub(crate) fn is_blended(&self) -> bool {
        self.desc.glass.is_some_and(|glass| glass.blended)
    }

    pub(crate) fn look(&self) -> MaterialLook {
        let program = self
            .desc
            .program
            .map_or(0, |program| program.0 as usize + 1);
        MaterialLook {
            program,
            coated: program > 0 || self.desc.coat > 0.0,
            variant: self.variant,
            layer: if self.is_blended() {
                Layer::Tint
            } else {
                Layer::Solid
            },
        }
    }
}

#[derive(Debug)]
pub struct PbrScene {
    pub sun: Sun,
    pub environment: EnvironmentLighting,
    pub fog: Fog,
    pub shadows: ShadowSettings,
    pub cluster_depth: ClusterDepth,
    pub lights: Vec<PointLight>,
    pub lamps: Vec<Lamp>,
    pub tracing: Tracing,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) rays: Option<rays::Rays>,
    config: PbrConfig,
    pub(crate) layouts: PbrLayouts,
    pub(crate) geometry: Geometry,
    pub(crate) skins: Skins,
    pub(crate) bends: Vec<bends::Bent>,
    pub(crate) bend_programs: Vec<String>,
    pub(crate) morphs: morphs::Morphs,
    pub(crate) materials: Vec<MaterialSlot>,
    material_buffer: TrackedBuffer,
    pub(crate) programs: Vec<String>,
    row_buffer: TrackedBuffer,
    row_cursor: u32,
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
    lamp_buffer: TrackedBuffer,
    _lamp_fit: TrackedTexture,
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
    lamps: wgpu::Buffer,
    lamp_fit: wgpu::TextureView,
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
                entry(10, self.lamps.as_entire_binding()),
                entry(11, wgpu::BindingResource::TextureView(&self.lamp_fit)),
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
        let traced = config.trace && gpu.traces();
        let geometry = Geometry::new(
            gpu,
            GeometryLimits {
                vertices: config.vertex_capacity,
                indices: config.index_capacity,
                instances: config.max_instances,
                batches: config.max_batches,
                groups: config.max_groups,
                skinned: config.max_skinned_vertices,
                traced,
            },
        );
        let skins = Skins::new(gpu, config.max_skinned_vertices, config.max_joints);
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let material_buffer = gpu.buffer(
            "pbr.materials",
            u64::from(config.max_materials.max(1)) * size_of::<GpuMaterial>() as u64,
            storage,
            MemoryCategory::Buffers,
        );
        let row_buffer = gpu.buffer(
            "pbr.program_rows",
            u64::from(config.max_program_rows.max(1)) * size_of::<[f32; 4]>() as u64,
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
                entry(5, skins.previous_buffer.as_entire_binding()),
                entry(6, row_buffer.as_entire_binding()),
            ],
        });
        let lamp_buffer = gpu.uniform_buffer::<[GpuLamp; MAX_LAMPS]>("pbr.lamps");
        let lamp_fit = fit_texture(gpu);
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
            lamps: (*lamp_buffer).clone(),
            lamp_fit: lamp_fit.create_view(&wgpu::TextureViewDescriptor::default()),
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
            lamps: Vec::with_capacity(MAX_LAMPS),
            tracing: Tracing::default(),
            #[cfg(not(target_arch = "wasm32"))]
            rays: traced.then(|| rays::Rays::new(gpu, &config)),
            config,
            layouts,
            geometry,
            skins,
            bends: Vec::new(),
            bend_programs: Vec::new(),
            morphs: morphs::Morphs::default(),
            materials: Vec::with_capacity(config.max_materials as usize),
            material_buffer,
            programs: Vec::new(),
            row_buffer,
            row_cursor: 0,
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
            lamp_buffer,
            _lamp_fit: lamp_fit,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn traced(&self) -> bool {
        self.rays.is_some()
    }

    #[cfg(target_arch = "wasm32")]
    pub fn traced(&self) -> bool {
        false
    }

    pub fn config(&self) -> &PbrConfig {
        &self.config
    }

    pub fn add_mesh(&mut self, gpu: &Gpu, mesh: &MeshData) -> Result<MeshId, PbrError> {
        self.geometry.add_mesh(gpu, mesh)
    }

    pub fn add_skin(
        &mut self,
        gpu: &Gpu,
        rest: MeshId,
        mesh: &MeshData,
        influences: &[Influence],
    ) -> Result<SkinId, PbrError> {
        let rest = *self.mesh(rest);
        self.skins.add(gpu, rest, mesh, influences)
    }

    pub fn add_joints(&mut self, count: u32) -> Result<JointsId, PbrError> {
        self.skins.add_joints(count)
    }

    pub fn add_skinned_mesh(
        &mut self,
        gpu: &Gpu,
        skin: SkinId,
        joints: JointsId,
    ) -> Result<MeshId, PbrError> {
        let mesh = self.geometry.meshes.len() as u32;
        let record = self.skins.add_mesh(gpu, skin, joints, mesh, None)?;
        Ok(self.geometry.adopt(record))
    }

    pub fn add_bend(&mut self, source: impl Into<String>) -> BendId {
        self.bend_programs.push(source.into());
        BendId(self.bend_programs.len() as u32 - 1)
    }

    pub(crate) fn bends_meshes(&self) -> bool {
        !self.bend_programs.is_empty()
    }

    pub fn add_bent_mesh(
        &mut self,
        gpu: &Gpu,
        mesh: &MeshData,
        bend: BendId,
        rows: &[[f32; 4]],
        reach: f32,
    ) -> Result<MeshId, PbrError> {
        let rest = self.add_mesh(gpu, mesh)?;
        let rest = *self.mesh(rest);
        let out = self.skins.take_from_end(rest.vertex_count)?;
        let id = self.geometry.meshes.len() as u32;
        self.bends
            .push(bends::Bent::new(gpu, bend, mesh, &rest, (id, out), rows)?);
        Ok(self.geometry.adopt(MeshRecord {
            base_vertex: out as i32,
            sphere: Sphere {
                radius: rest.sphere.radius + reach,
                ..rest.sphere
            },
            ..rest
        }))
    }

    pub fn set_bend_rows(
        &mut self,
        gpu: &Gpu,
        mesh: MeshId,
        rows: &[[f32; 4]],
    ) -> Result<(), PbrError> {
        match self.bends.iter_mut().find(|bent| bent.mesh == mesh.0) {
            Some(bent) => bent.set_rows(gpu, rows),
            None => Ok(()),
        }
    }

    pub fn add_skinned_morph(
        &mut self,
        gpu: &Gpu,
        skin: SkinId,
        joints: JointsId,
        morphed: MeshId,
    ) -> Result<MeshId, PbrError> {
        let mesh = self.geometry.meshes.len() as u32;
        let rest = (morphed.0, self.mesh(morphed).base_vertex as u32);
        let record = self.skins.add_mesh(gpu, skin, joints, mesh, Some(rest))?;
        Ok(self.geometry.adopt(record))
    }

    pub fn add_morph(
        &mut self,
        gpu: &Gpu,
        rest: MeshId,
        mesh: &MeshData,
        targets: &[MorphTarget],
    ) -> Result<MorphId, PbrError> {
        let rest = *self.mesh(rest);
        self.morphs.add(gpu, rest, mesh, targets)
    }

    pub fn add_morphed_mesh(&mut self, gpu: &Gpu, morph: MorphId) -> Result<MeshId, PbrError> {
        let out = self.skins.take_from_end(self.morphs.vertices(morph))?;
        let mesh = self.geometry.meshes.len() as u32;
        let record = self.morphs.add_mesh(gpu, morph, mesh, out);
        Ok(self.geometry.adopt(record))
    }

    pub fn set_morph(&mut self, gpu: &Gpu, mesh: MeshId, weights: &[f32]) -> Result<(), PbrError> {
        if let Some((sphere, swell)) = self.morphs.set_weights(gpu, mesh.0, weights)? {
            self.geometry.reshape(mesh.0, sphere);
            self.skins.swell(mesh.0, swell);
        }
        Ok(())
    }

    pub fn set_joints(
        &mut self,
        joints: JointsId,
        transforms: &[Affine3A],
    ) -> Result<(), PbrError> {
        self.skins.set_joints(joints, transforms)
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
        let row = self.row_cursor;
        let rows = desc.rows.len() as u32;
        if rows > self.config.max_program_rows - row {
            return Err(PbrError::TooMany {
                what: "program rows",
                max: self.config.max_program_rows,
            });
        }
        self.row_cursor += rows;
        self.write_material(gpu, index as u32, row, &desc);
        self.materials.push(MaterialSlot {
            sampler: desc.sampling.sampler(&gpu.device),
            variant: Variant::of(&desc),
            desc,
            group: None,
            row,
        });
        Ok(MaterialId(index as u32))
    }

    fn write_material(&self, gpu: &Gpu, index: u32, row: u32, desc: &MaterialDesc) {
        gpu.queue.write_buffer(
            &self.material_buffer,
            u64::from(index) * size_of::<GpuMaterial>() as u64,
            bytemuck::bytes_of(&desc.gpu(row)),
        );
        if !desc.rows.is_empty() {
            gpu.queue.write_buffer(
                &self.row_buffer,
                u64::from(row) * size_of::<[f32; 4]>() as u64,
                bytemuck::cast_slice(&desc.rows),
            );
        }
    }

    pub fn add_program(&mut self, source: impl Into<String>) -> ProgramId {
        self.programs.push(source.into());
        ProgramId(self.programs.len() as u32 - 1)
    }

    pub fn set_material(
        &mut self,
        gpu: &Gpu,
        material: MaterialId,
        desc: MaterialDesc,
    ) -> Result<(), PbrError> {
        let slot = &self.materials[material.0 as usize];
        if desc.rows.len() != slot.desc.rows.len() {
            return Err(PbrError::ProgramRows {
                expected: slot.desc.rows.len() as u32,
                given: desc.rows.len() as u32,
            });
        }
        self.write_material(gpu, material.0, slot.row, &desc);
        let slot = &mut self.materials[material.0 as usize];
        self.geometry.moved |=
            slot.variant.masked != desc.masked() || slot.is_glass() != desc.glass.is_some();
        slot.variant = Variant::of(&desc);
        slot.desc = desc;
        slot.group = None;
        Ok(())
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
                let slot = &materials[id.0 as usize];
                slot.look().order()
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

    pub fn set_batch_seen(&mut self, batch: BatchId, seen: bool) {
        self.geometry.batches[batch.0 as usize].seen = seen;
        self.geometry.moved = true;
    }

    pub fn set_batch_drawn(&mut self, batch: BatchId, drawn: bool) {
        self.geometry.batches[batch.0 as usize].drawn = drawn;
        self.geometry.moved = true;
    }

    pub fn set_batch_mirrored(&mut self, batch: BatchId, mirrored: bool) {
        self.geometry.batches[batch.0 as usize].hand =
            if mirrored { Hand::Mirrored } else { Hand::Kept };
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
        #[cfg(not(target_arch = "wasm32"))]
        self.sync_rays(gpu, assets, stale);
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

    #[cfg(not(target_arch = "wasm32"))]
    fn sync_rays(&mut self, gpu: &Gpu, assets: &AssetServer, stale: bool) {
        let Some(rays) = &mut self.rays else {
            return;
        };
        if rays.group.is_some() && !stale && self.materials.iter().all(|slot| slot.group.is_some())
        {
            return;
        }
        let blank = &assets.fallback(Fallback::White).view;
        let maps = self.materials.iter().map(|slot| {
            let [base_color, _, _, _, emissive] = slot.desc.textures.views(assets);
            [base_color, emissive]
        });
        rays.bind(gpu, &self.geometry, blank, maps);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn place_rays(&mut self, gpu: &Gpu, posed: bool) {
        let Some(rays) = &mut self.rays else {
            return;
        };
        rays.pose += u64::from(posed);
        if std::mem::take(&mut self.geometry.moved) {
            let materials = &self.materials;
            rays.place(gpu, &self.geometry, |material| {
                let slot = &materials[material as usize];
                slot.variant.masked || slot.is_glass()
            });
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
        if self.lamps.len() > MAX_LAMPS {
            return Err(PbrError::TooMany {
                what: "lamps",
                max: MAX_LAMPS as u32,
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
        #[cfg(not(target_arch = "wasm32"))]
        self.place_rays(
            gpu,
            self.skins.posed || self.morphs.posed() || !self.bends.is_empty(),
        );
        self.morphs.advance();
        let geometry = &mut self.geometry;
        self.skins
            .upload(gpu, |mesh, sphere| geometry.reshape(mesh, sphere));
        self.geometry.cull(&self.frusta);
        self.geometry.upload(gpu);
        if !self.lights.is_empty() {
            gpu.queue
                .write_buffer(&self.light_buffer, 0, bytemuck::cast_slice(&self.lights));
        }
        if !self.lamps.is_empty() {
            let mut lamps = [GpuLamp::default(); MAX_LAMPS];
            for (slot, lamp) in lamps.iter_mut().zip(&self.lamps) {
                *slot = lamp.gpu();
            }
            gpu.queue
                .write_buffer(&self.lamp_buffer, 0, bytemuck::cast_slice(&lamps));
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

    pub(crate) fn looks(&self) -> impl Iterator<Item = MaterialLook> + Clone + '_ {
        let batches = self.geometry.batches.iter();
        let mirrored = batches.filter(|batch| batch.hand == Hand::Mirrored);
        self.materials
            .iter()
            .map(MaterialSlot::look)
            .chain(mirrored.map(|batch| self.look_of(batch)))
    }

    pub(crate) fn look_of(&self, batch: &Batch) -> MaterialLook {
        let mut look = self.materials[batch.material.0 as usize].look();
        look.variant.hand = batch.hand;
        look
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
            counts: [self.lights.len() as u32, self.lamps.len() as u32, 0, 0],
            atmosphere: [fog.scatter, fog.scatter_power.max(1.0), fog.sky, 0.0],
            trace: [
                self.tracing.sun_radius.tan(),
                self.tracing.brightest,
                f32::from(u8::from(self.tracing.bounce)),
                self.tracing.roughest_mirror,
            ],
            backdrop: self
                .environment
                .backdrop
                .map_or([0.0; 4], |color| color.extend(1.0).to_array()),
        }
    }
}
