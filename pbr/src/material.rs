use zenith_core::assets::{AssetServer, Fallback, TextureHandle};
use zenith_core::mesh::MeshData;
use zenith_core::wgpu;

pub const FLAG_NORMAL_MAP: u32 = 1;
pub const FLAG_ALPHA_MASK: u32 = 2;
pub const FLAG_DOUBLE_SIDED: u32 = 4;
pub const FLAG_DITHERED: u32 = 8;
pub const FLAG_PLAIN_VERTICES: u32 = 16;
const FLAG_COAT_MAP: u32 = 1 << 5;
const FLAG_BLENDED: u32 = 1 << 6;

pub fn gltf_tangents(mesh: &mut MeshData) {
    mesh.compute_tangents();
    for vertex in &mut mesh.vertices {
        vertex.tangent[3] = -vertex.tangent[3];
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProgramId(pub(crate) u32);

#[derive(Clone, Debug)]
pub enum TextureSource {
    Asset(TextureHandle),
    View(wgpu::TextureView),
}

impl TextureSource {
    fn view<'a>(
        source: Option<&'a Self>,
        assets: &'a AssetServer,
        fallback: Fallback,
    ) -> &'a wgpu::TextureView {
        match source {
            Some(Self::Asset(handle)) => assets.texture(*handle),
            Some(Self::View(view)) => view,
            None => &assets.fallback(fallback).view,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MaterialTextures {
    pub base_color: Option<TextureSource>,
    pub metallic_roughness: Option<TextureSource>,
    pub normal: Option<TextureSource>,
    pub occlusion: Option<TextureSource>,
    pub emissive: Option<TextureSource>,
}

impl MaterialTextures {
    pub(crate) fn views<'a>(&'a self, assets: &'a AssetServer) -> [&'a wgpu::TextureView; 5] {
        [
            TextureSource::view(self.base_color.as_ref(), assets, Fallback::White),
            TextureSource::view(self.metallic_roughness.as_ref(), assets, Fallback::White),
            TextureSource::view(self.normal.as_ref(), assets, Fallback::FlatNormal),
            TextureSource::view(self.occlusion.as_ref(), assets, Fallback::White),
            TextureSource::view(self.emissive.as_ref(), assets, Fallback::White),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode {
    Opaque,
    Mask(f32),
    Dithered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampling {
    pub address_u: wgpu::AddressMode,
    pub address_v: wgpu::AddressMode,
    pub mag_filter: wgpu::FilterMode,
    pub min_filter: wgpu::FilterMode,
    pub mipmap_filter: wgpu::MipmapFilterMode,
}

impl Default for Sampling {
    fn default() -> Self {
        Self {
            address_u: wgpu::AddressMode::Repeat,
            address_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
        }
    }
}

impl Sampling {
    pub(crate) fn sampler(self, device: &wgpu::Device) -> wgpu::Sampler {
        let filtered = self.mag_filter == wgpu::FilterMode::Linear
            && self.min_filter == wgpu::FilterMode::Linear
            && self.mipmap_filter == wgpu::MipmapFilterMode::Linear;
        device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("pbr.material"),
            address_mode_u: self.address_u,
            address_mode_v: self.address_v,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: self.mag_filter,
            min_filter: self.min_filter,
            mipmap_filter: self.mipmap_filter,
            anisotropy_clamp: if filtered { 16 } else { 1 },
            ..Default::default()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    pub share: f32,
    pub ior: f32,
    pub thickness: f32,
    pub depth_color: [f32; 3],
    pub color_depth: f32,
    pub blended: bool,
}

impl Default for Glass {
    fn default() -> Self {
        Self {
            share: 1.0,
            ior: 1.5,
            thickness: 1.0,
            depth_color: [1.0; 3],
            color_depth: f32::INFINITY,
            blended: false,
        }
    }
}

impl Glass {
    fn absorption(&self) -> [f32; 3] {
        let depth = if self.blended { 1.0 } else { self.color_depth };
        self.depth_color
            .map(|kept| -kept.clamp(1e-4, 1.0).ln() / depth.max(1e-4))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Facing {
    #[default]
    Winding,
    Normals,
}

#[derive(Clone, Debug)]
pub struct MaterialDesc {
    pub program: Option<ProgramId>,
    pub rows: Vec<[f32; 4]>,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub emissive_strength: f32,
    pub normal_scale: f32,
    pub occlusion_strength: f32,
    pub alpha: AlphaMode,
    pub double_sided: bool,
    pub coat: f32,
    pub coat_roughness: f32,
    pub coat_ior: f32,
    pub coat_darkening: f32,
    pub coat_mapped: bool,
    pub reflectance: f32,
    pub vertex_colors: bool,
    pub facing: Facing,
    pub glass: Option<Glass>,
    pub textures: MaterialTextures,
    pub sampling: Sampling,
}

impl Default for MaterialDesc {
    fn default() -> Self {
        Self {
            program: None,
            rows: Vec::new(),
            base_color: [1.0; 4],
            metallic: 1.0,
            roughness: 1.0,
            emissive: [0.0; 3],
            emissive_strength: 1.0,
            normal_scale: 1.0,
            occlusion_strength: 1.0,
            alpha: AlphaMode::Opaque,
            double_sided: false,
            coat: 0.0,
            coat_roughness: 0.0,
            coat_ior: 1.5,
            coat_darkening: 0.0,
            coat_mapped: false,
            reflectance: 0.04,
            vertex_colors: true,
            facing: Facing::Winding,
            glass: None,
            textures: MaterialTextures::default(),
            sampling: Sampling::default(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuMaterial {
    base_color: [f32; 4],
    emissive: [f32; 3],
    emissive_strength: f32,
    metallic: f32,
    roughness: f32,
    normal_scale: f32,
    occlusion_strength: f32,
    alpha_cutoff: f32,
    flags: u32,
    coat: f32,
    coat_roughness: f32,
    program_row: u32,
    transmission: f32,
    ior: f32,
    thickness: f32,
    absorption: [f32; 3],
    reflectance: f32,
    coat_ior: f32,
    coat_darkening: f32,
    hit_program: u32,
    pad: u32,
}

impl MaterialDesc {
    pub fn masked(&self) -> bool {
        self.alpha != AlphaMode::Opaque
    }

    pub(crate) fn gpu(&self, program_row: u32) -> GpuMaterial {
        let mut flags = 0;
        if self.textures.normal.is_some() {
            flags |= FLAG_NORMAL_MAP;
        }
        let alpha_cutoff = match self.alpha {
            AlphaMode::Opaque => 0.0,
            AlphaMode::Mask(cutoff) => {
                flags |= FLAG_ALPHA_MASK;
                cutoff
            }
            AlphaMode::Dithered => {
                flags |= FLAG_ALPHA_MASK | FLAG_DITHERED;
                0.5
            }
        };
        if self.double_sided {
            flags |= FLAG_DOUBLE_SIDED;
        }
        if self.coat_mapped {
            flags |= FLAG_COAT_MAP;
        }
        if !self.vertex_colors {
            flags |= FLAG_PLAIN_VERTICES;
        }
        let glass = self.glass.unwrap_or(Glass {
            share: 0.0,
            ..Glass::default()
        });
        if glass.blended {
            flags |= FLAG_BLENDED;
        }
        GpuMaterial {
            base_color: self.base_color,
            emissive: self.emissive,
            emissive_strength: self.emissive_strength,
            metallic: self.metallic,
            roughness: self.roughness,
            normal_scale: self.normal_scale,
            occlusion_strength: self.occlusion_strength,
            alpha_cutoff,
            flags,
            coat: self.coat.clamp(0.0, 1.0),
            coat_roughness: self.coat_roughness,
            program_row,
            transmission: glass.share.clamp(0.0, 1.0),
            ior: glass.ior.max(1.0),
            thickness: glass.thickness,
            absorption: glass.absorption(),
            reflectance: self.reflectance,
            coat_ior: self.coat_ior.max(1.0),
            coat_darkening: self.coat_darkening.clamp(0.0, 1.0),
            hit_program: self.program.map_or(0, |program| program.0 + 1),
            pad: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Hand {
    #[default]
    Kept,
    Mirrored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Variant {
    pub masked: bool,
    pub double_sided: bool,
    pub by_normals: bool,
    pub hand: Hand,
}

impl Variant {
    pub const COUNT: usize = 16;
    pub const COMMON: [Self; 4] = [
        Self::of_winding(false, false),
        Self::of_winding(true, false),
        Self::of_winding(false, true),
        Self::of_winding(true, true),
    ];

    const fn of_winding(masked: bool, double_sided: bool) -> Self {
        Self {
            masked,
            double_sided,
            by_normals: false,
            hand: Hand::Kept,
        }
    }

    pub fn of(desc: &MaterialDesc) -> Self {
        Self {
            masked: desc.masked(),
            double_sided: desc.double_sided,
            by_normals: desc.facing == Facing::Normals,
            hand: Hand::Kept,
        }
    }

    pub fn index(self) -> usize {
        usize::from(self.masked)
            + 2 * usize::from(self.double_sided)
            + 4 * usize::from(self.by_normals)
            + 8 * usize::from(self.hand == Hand::Mirrored)
    }

    pub fn cull(self) -> Option<wgpu::Face> {
        let hidden = match self.hand {
            Hand::Kept => wgpu::Face::Back,
            Hand::Mirrored => wgpu::Face::Front,
        };
        (!self.double_sided).then_some(hidden)
    }

    pub fn constants(self) -> [(&'static str, f64); 3] {
        [
            ("ALPHA_MASK", self.masked),
            ("BY_NORMALS", self.by_normals),
            ("MIRRORED", self.hand == Hand::Mirrored),
        ]
        .map(|(name, on)| (name, f64::from(u8::from(on))))
    }
}
