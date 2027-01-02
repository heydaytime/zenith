use std::collections::HashMap;

use zenith_core::Gpu;
use zenith_core::assets::{
    AssetError, AssetServer, BytesHandle, Fallback, LoadState, TextureHandle, TextureOptions,
};
use zenith_core::glam::{Affine3A, Vec3};
use zenith_pbr::material::{MaterialDesc, TextureSource};
use zenith_pbr::pack::Sphere;
use zenith_pbr::{BatchId, Instance, MaterialId, MeshId, MorphId, PbrScene, SkinId};

use crate::error::GltfError;
use crate::parse::{
    ImageSource, ModelData, TextureSlot, external_buffers, parse_document, resolve_buffers,
};
use crate::pose::{ClipData, NodeData, SkinData};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelDraw {
    pub mesh: MeshId,
    pub material: MaterialId,
    pub look: Option<usize>,
    pub node: usize,
    pub skin: Option<(SkinId, usize)>,
    pub morph: Option<MorphId>,
    pub transform: Affine3A,
}

#[derive(Clone, Debug)]
pub struct Look {
    pub name: String,
    pub desc: MaterialDesc,
}

#[derive(Clone, Debug)]
pub struct Model {
    pub path: String,
    pub looks: Vec<Look>,
    pub nodes: Vec<NodeData>,
    pub skins: Vec<SkinData>,
    pub clips: Vec<ClipData>,
    pub draws: Vec<ModelDraw>,
    pub bounds: Sphere,
    textures: Vec<TextureHandle>,
}

pub fn texture_options(slot: TextureSlot) -> TextureOptions {
    match slot {
        TextureSlot::BaseColor => TextureOptions::COLOR,
        TextureSlot::MetallicRoughness | TextureSlot::Occlusion => TextureOptions {
            fallback: Fallback::White,
            ..TextureOptions::DATA
        },
        TextureSlot::Normal => TextureOptions::NORMAL,
        TextureSlot::Emissive => TextureOptions {
            fallback: Fallback::Black,
            ..TextureOptions::COLOR
        },
    }
}

fn union(spheres: impl Iterator<Item = Sphere>) -> Sphere {
    let spheres: Vec<Sphere> = spheres.collect();
    let Some(first) = spheres.first() else {
        return Sphere {
            center: Vec3::ZERO,
            radius: 0.0,
        };
    };
    let (min, max) = spheres
        .iter()
        .fold((first.center, first.center), |(min, max), sphere| {
            (
                min.min(sphere.center - sphere.radius),
                max.max(sphere.center + sphere.radius),
            )
        });
    let center = (min + max) * 0.5;
    let radius = spheres
        .iter()
        .map(|sphere| center.distance(sphere.center) + sphere.radius)
        .fold(0.0, f32::max);
    Sphere { center, radius }
}

impl Model {
    pub fn upload(
        data: ModelData,
        gpu: &Gpu,
        assets: &mut AssetServer,
        scene: &mut PbrScene,
    ) -> Result<Self, GltfError> {
        let mut handles: HashMap<(usize, TextureSlot), TextureHandle> = HashMap::new();
        let mut materials = Vec::with_capacity(data.materials.len());
        let mut looks = Vec::with_capacity(data.materials.len());
        for material in &data.materials {
            let mut desc = material.desc.clone();
            for (slot, image) in TextureSlot::ALL.into_iter().zip(material.images) {
                let Some(image) = image else { continue };
                let handle = *handles.entry((image, slot)).or_insert_with(|| {
                    let options = texture_options(slot);
                    let image = &data.images[image];
                    match &image.source {
                        ImageSource::Embedded { bytes, mime } => {
                            assets.load_texture_bytes(&image.label, bytes.clone(), mime, options)
                        }
                        ImageSource::External(path) => assets.load_texture(path, options),
                    }
                });
                let source = Some(TextureSource::Asset(handle));
                match slot {
                    TextureSlot::BaseColor => desc.textures.base_color = source,
                    TextureSlot::MetallicRoughness => desc.textures.metallic_roughness = source,
                    TextureSlot::Normal => desc.textures.normal = source,
                    TextureSlot::Occlusion => desc.textures.occlusion = source,
                    TextureSlot::Emissive => desc.textures.emissive = source,
                }
            }
            looks.push(Look {
                name: material.name.clone(),
                desc: desc.clone(),
            });
            materials.push(scene.add_material(gpu, desc)?);
        }
        let mut default_material = None;
        let mut meshes = Vec::with_capacity(data.primitives.len());
        for primitive in &data.primitives {
            let mesh = scene.add_mesh(gpu, &primitive.mesh)?;
            let material = if let Some(index) = primitive.material {
                materials[index]
            } else if let Some(material) = default_material {
                material
            } else {
                let material =
                    scene.add_material(gpu, zenith_pbr::material::MaterialDesc::default())?;
                default_material = Some(material);
                material
            };
            let skin = if primitive.influences.is_empty() {
                None
            } else {
                Some(scene.add_skin(gpu, mesh, &primitive.mesh, &primitive.influences)?)
            };
            let morph = if primitive.morphs.is_empty() {
                None
            } else {
                Some(scene.add_morph(gpu, mesh, &primitive.mesh, &primitive.morphs)?)
            };
            meshes.push((mesh, material, primitive.material, skin, morph));
        }
        let draws: Vec<ModelDraw> = data
            .draws
            .iter()
            .map(|draw| {
                let (mesh, material, look, skin, morph) = meshes[draw.primitive];
                ModelDraw {
                    mesh,
                    material,
                    look,
                    node: draw.node,
                    skin: skin.zip(draw.skin),
                    morph,
                    transform: draw.transform,
                }
            })
            .collect();
        let bounds = union(
            draws
                .iter()
                .map(|draw| scene.mesh(draw.mesh).sphere.transformed(&draw.transform)),
        );
        Ok(Self {
            path: data.path,
            looks,
            nodes: data.nodes,
            skins: data.skins,
            clips: data.clips,
            draws,
            bounds,
            textures: handles.into_values().collect(),
        })
    }

    pub fn spawn(
        &self,
        scene: &mut PbrScene,
        root: Affine3A,
        group: u16,
        shadows: bool,
    ) -> Result<Vec<BatchId>, GltfError> {
        let mut batches: Vec<(MeshId, MaterialId, Vec<Affine3A>)> = Vec::new();
        for draw in &self.draws {
            let transform = root * draw.transform;
            match batches
                .iter_mut()
                .find(|(mesh, material, _)| *mesh == draw.mesh && *material == draw.material)
            {
                Some((_, _, transforms)) => transforms.push(transform),
                None => batches.push((draw.mesh, draw.material, vec![transform])),
            }
        }
        batches
            .into_iter()
            .map(|(mesh, material, transforms)| {
                let batch = scene.add_batch(mesh, material, transforms.len() as u32, shadows)?;
                for transform in transforms {
                    scene.push_instance(
                        batch,
                        &Instance {
                            group,
                            ..Instance::new(transform)
                        },
                    )?;
                }
                Ok(batch)
            })
            .collect()
    }

    pub fn textures_loading(&self, assets: &AssetServer) -> usize {
        self.textures
            .iter()
            .filter(|handle| assets.texture_state(**handle) == LoadState::Pending)
            .count()
    }

    pub fn check(&self, assets: &AssetServer) -> Result<(), GltfError> {
        for handle in &self.textures {
            if let Some(error) = assets.error(handle.id()) {
                return Err(GltfError::Asset {
                    path: assets.path(handle.id()).unwrap_or_default().to_owned(),
                    source: error.clone(),
                });
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
enum Stage {
    Document,
    Buffers {
        gltf: Box<gltf::Gltf>,
        external: Vec<(usize, String, BytesHandle)>,
    },
    Done,
}

#[derive(Debug)]
pub struct ModelLoad {
    path: String,
    document: BytesHandle,
    stage: Stage,
}

fn bytes_failed(assets: &AssetServer, path: &str, handle: BytesHandle) -> GltfError {
    GltfError::Asset {
        path: path.to_owned(),
        source: assets
            .error(handle.id())
            .cloned()
            .unwrap_or(AssetError::Disconnected),
    }
}

impl ModelLoad {
    pub fn start(assets: &mut AssetServer, path: &str) -> Self {
        Self {
            path: path.to_owned(),
            document: assets.load_bytes(path),
            stage: Stage::Document,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn finished(&self) -> bool {
        matches!(self.stage, Stage::Done)
    }

    pub fn poll(
        &mut self,
        gpu: &Gpu,
        assets: &mut AssetServer,
        scene: &mut PbrScene,
    ) -> Result<Option<Model>, GltfError> {
        if let Stage::Document = self.stage {
            match assets.bytes_state(self.document) {
                LoadState::Pending => return Ok(None),
                LoadState::Failed => {
                    self.stage = Stage::Done;
                    return Err(bytes_failed(assets, &self.path, self.document));
                }
                LoadState::Ready => {}
            }
            let bytes = assets
                .bytes(self.document)
                .ok_or_else(|| bytes_failed(assets, &self.path, self.document))?;
            let gltf = parse_document(&self.path, bytes)?;
            let external = external_buffers(&self.path, &gltf.document)
                .into_iter()
                .map(|(index, path)| {
                    let handle = assets.load_bytes(&path);
                    (index, path, handle)
                })
                .collect();
            self.stage = Stage::Buffers {
                gltf: Box::new(gltf),
                external,
            };
        }
        let Stage::Buffers { external, .. } = &self.stage else {
            return Ok(None);
        };
        for (_, path, handle) in external {
            match assets.bytes_state(*handle) {
                LoadState::Pending => return Ok(None),
                LoadState::Failed => return Err(bytes_failed(assets, path, *handle)),
                LoadState::Ready => {}
            }
        }
        let Stage::Buffers { mut gltf, external } = std::mem::replace(&mut self.stage, Stage::Done)
        else {
            return Ok(None);
        };
        let mut fetch = |index: usize| {
            let (_, path, handle) = external
                .iter()
                .find(|(buffer, _, _)| *buffer == index)
                .ok_or_else(|| GltfError::MissingBlob {
                    path: self.path.clone(),
                })?;
            assets
                .bytes(*handle)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| bytes_failed(assets, path, *handle))
        };
        let buffers = resolve_buffers(&self.path, &mut gltf, &mut fetch)?;
        let data = ModelData::build(&self.path, &gltf.document, &buffers)?;
        Model::upload(data, gpu, assets, scene).map(Some)
    }
}
