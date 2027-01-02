use std::collections::HashMap;

use gltf::mesh::Mode;
use gltf::texture::{MagFilter, MinFilter, WrappingMode};
use zenith_core::glam::{Affine3A, Mat4, Quat, Vec2, Vec3};
use zenith_core::mesh::{MeshData, Vertex};
use zenith_core::wgpu;
use zenith_pbr::material::{AlphaMode, Glass, MaterialDesc, Sampling, gltf_tangents};

use zenith_pbr::{Influence, MorphTarget};

use crate::error::GltfError;
use crate::pose::{Channel, ClipData, Easing, Keys, NodeData, Placement, SkinData};
use crate::uri::{decode_data_uri, is_data_uri, resolve};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextureSlot {
    BaseColor,
    MetallicRoughness,
    Normal,
    Occlusion,
    Emissive,
}

impl TextureSlot {
    pub const ALL: [Self; 5] = [
        Self::BaseColor,
        Self::MetallicRoughness,
        Self::Normal,
        Self::Occlusion,
        Self::Emissive,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageSource {
    Embedded { bytes: Vec<u8>, mime: String },
    External(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageData {
    pub label: String,
    pub source: ImageSource,
}

#[derive(Clone, Debug)]
pub struct MaterialData {
    pub name: String,
    pub desc: MaterialDesc,
    pub images: [Option<usize>; 5],
}

#[derive(Clone, Debug)]
pub struct PrimitiveData {
    pub mesh: MeshData,
    pub material: Option<usize>,
    pub influences: Vec<Influence>,
    pub morphs: Vec<MorphTarget>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawData {
    pub primitive: usize,
    pub node: usize,
    pub skin: Option<usize>,
    pub transform: Affine3A,
}

#[derive(Clone, Debug)]
pub struct ModelData {
    pub path: String,
    pub images: Vec<ImageData>,
    pub materials: Vec<MaterialData>,
    pub primitives: Vec<PrimitiveData>,
    pub draws: Vec<DrawData>,
    pub nodes: Vec<NodeData>,
    pub skins: Vec<SkinData>,
    pub clips: Vec<ClipData>,
}

pub fn parse_document(path: &str, bytes: &[u8]) -> Result<gltf::Gltf, GltfError> {
    gltf::Gltf::from_slice(bytes).map_err(|error| GltfError::Parse {
        path: path.to_owned(),
        message: error.to_string(),
    })
}

pub fn external_buffers(path: &str, document: &gltf::Document) -> Vec<(usize, String)> {
    document
        .buffers()
        .filter_map(|buffer| match buffer.source() {
            gltf::buffer::Source::Uri(uri) if !is_data_uri(uri) => {
                Some((buffer.index(), resolve(path, uri)))
            }
            _ => None,
        })
        .collect()
}

pub fn resolve_buffers(
    path: &str,
    gltf: &mut gltf::Gltf,
    external: &mut dyn FnMut(usize) -> Result<Vec<u8>, GltfError>,
) -> Result<Vec<Vec<u8>>, GltfError> {
    let mut blob = gltf.blob.take();
    gltf.document
        .buffers()
        .map(|buffer| {
            let bytes = match buffer.source() {
                gltf::buffer::Source::Bin => blob.take().ok_or_else(|| GltfError::MissingBlob {
                    path: path.to_owned(),
                })?,
                gltf::buffer::Source::Uri(uri) if is_data_uri(uri) => {
                    decode_data_uri(uri)
                        .map_err(|reason| GltfError::DataUri {
                            path: path.to_owned(),
                            reason,
                        })?
                        .bytes
                }
                gltf::buffer::Source::Uri(_) => external(buffer.index())?,
            };
            if bytes.len() < buffer.length() {
                return Err(GltfError::BufferTooShort {
                    path: path.to_owned(),
                    buffer: buffer.index(),
                    expected: buffer.length(),
                    actual: bytes.len(),
                });
            }
            Ok(bytes)
        })
        .collect()
}

impl ModelData {
    pub fn build(
        path: &str,
        document: &gltf::Document,
        buffers: &[Vec<u8>],
    ) -> Result<Self, GltfError> {
        let images = document
            .images()
            .map(|image| image_data(path, &image, buffers))
            .collect::<Result<_, _>>()?;
        let materials = document
            .materials()
            .map(|material| material_data(path, &material))
            .collect::<Result<_, _>>()?;
        let scene = document
            .default_scene()
            .or_else(|| document.scenes().next())
            .ok_or_else(|| GltfError::NoScene {
                path: path.to_owned(),
            })?;
        let mut model = Self {
            path: path.to_owned(),
            images,
            materials,
            primitives: Vec::new(),
            draws: Vec::new(),
            nodes: Vec::new(),
            skins: Vec::new(),
            clips: Vec::new(),
        };
        let mut cache = HashMap::new();
        let mut order = vec![None; document.nodes().len()];
        let mut stack: Vec<(gltf::Node<'_>, Option<usize>, Mat4)> = scene
            .nodes()
            .map(|node| (node, None, Mat4::IDENTITY))
            .collect();
        while let Some((node, parent, above)) = stack.pop() {
            let world = above * Mat4::from_cols_array_2d(&node.transform().matrix());
            let at = model.nodes.len();
            order[node.index()] = Some(at);
            model.nodes.push(node_data(&node, parent));
            if let Some(mesh) = node.mesh() {
                let skin = node.skin().map(|skin| skin.index());
                let flipped = skin.is_none() && world.determinant() < 0.0;
                for primitive in mesh.primitives() {
                    let key = (mesh.index(), primitive.index(), flipped);
                    let index = if let Some(&index) = cache.get(&key) {
                        index
                    } else {
                        let data = primitive_data(path, &mesh, &primitive, buffers, flipped)?;
                        model.primitives.push(data);
                        cache.insert(key, model.primitives.len() - 1);
                        model.primitives.len() - 1
                    };
                    let skinned = !model.primitives[index].influences.is_empty();
                    model.draws.push(DrawData {
                        primitive: index,
                        node: at,
                        skin: skin.filter(|_| skinned),
                        transform: Affine3A::from_mat4(world),
                    });
                }
            }
            stack.extend(node.children().map(|child| (child, Some(at), world)));
        }
        model.skins = document
            .skins()
            .map(|skin| skin_data(path, &skin, buffers, &order))
            .collect::<Result<_, _>>()?;
        model.clips = document
            .animations()
            .map(|clip| clip_data(path, &clip, buffers, &order))
            .collect::<Result<_, _>>()?;
        Ok(model)
    }
}

fn morph_weights(node: &gltf::Node<'_>) -> Vec<f32> {
    let Some(mesh) = node.mesh() else {
        return Vec::new();
    };
    let targets = mesh
        .primitives()
        .map(|primitive| primitive.morph_targets().len())
        .max()
        .unwrap_or_default();
    let mut weights = node
        .weights()
        .or_else(|| mesh.weights())
        .unwrap_or_default()
        .to_vec();
    weights.resize(targets, 0.0);
    weights
}

fn node_data(node: &gltf::Node<'_>, parent: Option<usize>) -> NodeData {
    let (translation, rotation, scale) = node.transform().decomposed();
    NodeData {
        name: node.name().unwrap_or_default().to_owned(),
        parent,
        rest: Placement {
            translation: translation.into(),
            rotation: Quat::from_array(rotation).normalize(),
            scale: scale.into(),
        },
        weights: morph_weights(node),
    }
}

fn skin_data(
    path: &str,
    skin: &gltf::Skin<'_>,
    buffers: &[Vec<u8>],
    order: &[Option<usize>],
) -> Result<SkinData, GltfError> {
    let bad = |what| GltfError::BadSkin {
        path: path.to_owned(),
        index: skin.index(),
        what,
    };
    let joints = skin
        .joints()
        .map(|joint| order[joint.index()].ok_or_else(|| bad("a joint outside the scene")))
        .collect::<Result<Vec<_>, _>>()?;
    let reader = skin.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
    let inverse_bind = reader.read_inverse_bind_matrices().map_or_else(
        || vec![Affine3A::IDENTITY; joints.len()],
        |matrices| {
            matrices
                .map(|matrix| Affine3A::from_mat4(Mat4::from_cols_array_2d(&matrix)))
                .collect()
        },
    );
    if inverse_bind.len() < joints.len() {
        return Err(bad("a joint without a bind matrix"));
    }
    Ok(SkinData {
        joints,
        inverse_bind,
    })
}

fn clip_data(
    path: &str,
    clip: &gltf::Animation<'_>,
    buffers: &[Vec<u8>],
    order: &[Option<usize>],
) -> Result<ClipData, GltfError> {
    use gltf::animation::Interpolation;
    use gltf::animation::util::ReadOutputs;
    let bad = |what| GltfError::BadSkin {
        path: path.to_owned(),
        index: clip.index(),
        what,
    };
    let mut channels = Vec::new();
    for channel in clip.channels() {
        let Some(node) = order[channel.target().node().index()] else {
            continue;
        };
        let reader = channel.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
        let times: Vec<f32> = reader
            .read_inputs()
            .ok_or_else(|| bad("a channel without times"))?
            .collect();
        let keys = match reader
            .read_outputs()
            .ok_or_else(|| bad("a channel without values"))?
        {
            ReadOutputs::Translations(values) => {
                Keys::Translation(values.map(Vec3::from).collect())
            }
            ReadOutputs::Rotations(values) => {
                Keys::Rotation(values.into_f32().map(Quat::from_array).collect())
            }
            ReadOutputs::Scales(values) => Keys::Scale(values.map(Vec3::from).collect()),
            ReadOutputs::MorphTargetWeights(values) => Keys::Weights(values.into_f32().collect()),
        };
        channels.push(Channel {
            node,
            times,
            keys,
            easing: match channel.sampler().interpolation() {
                Interpolation::Step => Easing::Step,
                Interpolation::Linear => Easing::Linear,
                Interpolation::CubicSpline => Easing::Cubic,
            },
        });
    }
    let seconds = channels
        .iter()
        .filter_map(|channel| channel.times.last().copied())
        .fold(0.0, f32::max);
    Ok(ClipData {
        name: clip.name().unwrap_or_default().to_owned(),
        seconds,
        channels,
    })
}

fn image_data(
    path: &str,
    image: &gltf::Image<'_>,
    buffers: &[Vec<u8>],
) -> Result<ImageData, GltfError> {
    let label = format!("{path}#image{}", image.index());
    let source = match image.source() {
        gltf::image::Source::View { view, mime_type } => {
            let buffer = &buffers[view.buffer().index()];
            let range = view.offset()..view.offset() + view.length();
            let bytes = buffer.get(range).ok_or_else(|| GltfError::BufferTooShort {
                path: path.to_owned(),
                buffer: view.buffer().index(),
                expected: view.offset() + view.length(),
                actual: buffer.len(),
            })?;
            ImageSource::Embedded {
                bytes: bytes.to_vec(),
                mime: mime_type.to_owned(),
            }
        }
        gltf::image::Source::Uri { uri, mime_type } if is_data_uri(uri) => {
            let decoded = decode_data_uri(uri).map_err(|reason| GltfError::DataUri {
                path: path.to_owned(),
                reason,
            })?;
            let mime = mime_type
                .map(str::to_owned)
                .or(decoded.mime)
                .ok_or_else(|| GltfError::ImageMime {
                    path: path.to_owned(),
                    image: image.index(),
                })?;
            ImageSource::Embedded {
                bytes: decoded.bytes,
                mime,
            }
        }
        gltf::image::Source::Uri { uri, .. } => ImageSource::External(resolve(path, uri)),
    };
    Ok(ImageData { label, source })
}

fn sampling(sampler: &gltf::texture::Sampler<'_>) -> Sampling {
    let address = |mode| match mode {
        WrappingMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
        WrappingMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
        WrappingMode::Repeat => wgpu::AddressMode::Repeat,
    };
    let linear = wgpu::FilterMode::Linear;
    let nearest = wgpu::FilterMode::Nearest;
    let (min_filter, mipmap_filter) = match sampler.min_filter() {
        Some(MinFilter::Nearest | MinFilter::NearestMipmapNearest) => {
            (nearest, wgpu::MipmapFilterMode::Nearest)
        }
        Some(MinFilter::NearestMipmapLinear) => (nearest, wgpu::MipmapFilterMode::Linear),
        Some(MinFilter::LinearMipmapNearest) => (linear, wgpu::MipmapFilterMode::Nearest),
        Some(MinFilter::Linear | MinFilter::LinearMipmapLinear) | None => {
            (linear, wgpu::MipmapFilterMode::Linear)
        }
    };
    Sampling {
        address_u: address(sampler.wrap_s()),
        address_v: address(sampler.wrap_t()),
        mag_filter: match sampler.mag_filter() {
            Some(MagFilter::Nearest) => nearest,
            Some(MagFilter::Linear) | None => linear,
        },
        min_filter,
        mipmap_filter,
    }
}

fn material_data(path: &str, material: &gltf::Material<'_>) -> Result<MaterialData, GltfError> {
    let index = material.index().unwrap_or_default();
    let pbr = material.pbr_metallic_roughness();
    let alpha = match material.alpha_mode() {
        gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
        gltf::material::AlphaMode::Mask => AlphaMode::Mask(material.alpha_cutoff().unwrap_or(0.5)),
        gltf::material::AlphaMode::Blend => AlphaMode::Dithered,
    };
    let textures: [Option<(gltf::Texture<'_>, u32)>; 5] = [
        pbr.base_color_texture()
            .map(|info| (info.texture(), info.tex_coord())),
        pbr.metallic_roughness_texture()
            .map(|info| (info.texture(), info.tex_coord())),
        material
            .normal_texture()
            .map(|info| (info.texture(), info.tex_coord())),
        material
            .occlusion_texture()
            .map(|info| (info.texture(), info.tex_coord())),
        material
            .emissive_texture()
            .map(|info| (info.texture(), info.tex_coord())),
    ];
    if let Some(set) = textures
        .iter()
        .flatten()
        .map(|(_, set)| *set)
        .find(|set| *set != 0)
    {
        return Err(GltfError::TexCoordSet {
            path: path.to_owned(),
            material: index,
            set,
        });
    }
    let sampling = textures
        .iter()
        .flatten()
        .next()
        .map(|(texture, _)| sampling(&texture.sampler()))
        .unwrap_or_default();
    let shine = material
        .extension_value("KHR_materials_specular")
        .and_then(|specular| specular.get("specularFactor")?.as_f64())
        .map_or(1.0, |value| value as f32);
    let coat = material.extension_value("KHR_materials_clearcoat");
    let coated = |key: &str| {
        coat.and_then(|coat| coat.get(key)?.as_f64())
            .map_or(0.0, |value| value as f32)
    };
    let desc = MaterialDesc {
        glass: glass(material),
        base_color: pbr.base_color_factor(),
        metallic: pbr.metallic_factor(),
        roughness: pbr.roughness_factor(),
        emissive: material.emissive_factor(),
        emissive_strength: material.emissive_strength().unwrap_or(1.0),
        normal_scale: material
            .normal_texture()
            .map_or(1.0, |normal| normal.scale()),
        occlusion_strength: material
            .occlusion_texture()
            .map_or(1.0, |occlusion| occlusion.strength()),
        alpha,
        double_sided: material.double_sided(),
        coat: coated("clearcoatFactor"),
        coat_roughness: coated("clearcoatRoughnessFactor"),
        coat_mapped: shares_map(coat, &pbr),
        sampling,
        reflectance: 0.04 * shine,
        ..MaterialDesc::default()
    };
    Ok(MaterialData {
        name: material.name().unwrap_or_default().to_owned(),
        desc,
        images: textures.map(|texture| texture.map(|(texture, _)| texture.source().index())),
    })
}

fn shares_map(
    coat: Option<&gltf::json::Value>,
    pbr: &gltf::material::PbrMetallicRoughness<'_>,
) -> bool {
    let index = coat.and_then(|coat| coat.get("clearcoatTexture")?.get("index")?.as_u64());
    let shared = pbr
        .metallic_roughness_texture()
        .map(|info| info.texture().index() as u64);
    index.is_some() && index == shared
}

fn glass(material: &gltf::Material<'_>) -> Option<Glass> {
    let number = |extension: &str, key: &str| {
        let value = material.extension_value(extension)?.get(key)?.as_f64()?;
        Some(value as f32)
    };
    let share = number("KHR_materials_transmission", "transmissionFactor")?;
    let volume = "KHR_materials_volume";
    let depth_color = [0, 1, 2].map(|at| {
        material
            .extension_value(volume)
            .and_then(|volume| volume.get("attenuationColor")?.get(at)?.as_f64())
            .map_or(1.0, |kept| kept as f32)
    });
    (share > 0.0).then(|| Glass {
        share,
        ior: number("KHR_materials_ior", "ior").unwrap_or(1.5),
        thickness: number(volume, "thicknessFactor").unwrap_or(0.0),
        depth_color,
        color_depth: number(volume, "attenuationDistance").unwrap_or(f32::INFINITY),
        blended: false,
    })
}

fn triangle_list(mode: Mode, indices: Vec<u32>) -> Option<Vec<u32>> {
    match mode {
        Mode::Triangles => Some(indices),
        Mode::TriangleStrip => Some(
            indices
                .windows(3)
                .enumerate()
                .flat_map(|(index, window)| {
                    if index % 2 == 0 {
                        [window[0], window[1], window[2]]
                    } else {
                        [window[1], window[0], window[2]]
                    }
                })
                .collect(),
        ),
        Mode::TriangleFan => indices.split_first().map(|(&hub, rest)| {
            rest.windows(2)
                .flat_map(|pair| [hub, pair[0], pair[1]])
                .collect()
        }),
        Mode::Points | Mode::Lines | Mode::LineLoop | Mode::LineStrip => None,
    }
}

fn primitive_data(
    path: &str,
    mesh: &gltf::Mesh<'_>,
    primitive: &gltf::Primitive<'_>,
    buffers: &[Vec<u8>],
    flipped: bool,
) -> Result<PrimitiveData, GltfError> {
    let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
    let positions: Vec<[f32; 3]> = reader
        .read_positions()
        .ok_or_else(|| GltfError::MissingPositions {
            path: path.to_owned(),
            mesh: mesh.index(),
            primitive: primitive.index(),
        })?
        .collect();
    let count = positions.len();
    let indices: Vec<u32> = reader.read_indices().map_or_else(
        || (0..count as u32).collect(),
        |indices| indices.into_u32().collect(),
    );
    let mut indices =
        triangle_list(primitive.mode(), indices).ok_or_else(|| GltfError::UnsupportedMode {
            path: path.to_owned(),
            mesh: mesh.index(),
            primitive: primitive.index(),
            mode: format!("{:?}", primitive.mode()),
        })?;
    indices.truncate(indices.len() / 3 * 3);
    if let Some(&index) = indices.iter().find(|&&index| index as usize >= count) {
        return Err(GltfError::IndexOutOfRange {
            path: path.to_owned(),
            mesh: mesh.index(),
            primitive: primitive.index(),
            index,
            count,
        });
    }
    let uvs: Vec<[f32; 2]> = reader
        .read_tex_coords(0)
        .map_or_else(|| vec![[0.0; 2]; count], |uvs| uvs.into_f32().collect());
    let normals: Option<Vec<[f32; 3]>> = reader.read_normals().map(Iterator::collect);
    let tangents: Option<Vec<[f32; 4]>> = reader.read_tangents().map(Iterator::collect);
    let colors: Option<Vec<[u8; 4]>> = reader
        .read_colors(0)
        .map(|colors| colors.into_rgba_u8().collect());
    let mut influences: Vec<Influence> = match (reader.read_joints(0), reader.read_weights(0)) {
        (Some(joints), Some(weights)) => joints
            .into_u16()
            .zip(weights.into_f32())
            .map(|(joints, weights)| Influence { joints, weights })
            .collect(),
        _ => Vec::new(),
    };
    let rounded = normals.is_some();
    let mut data = match normals {
        Some(normals) => MeshData {
            vertices: (0..count)
                .map(|index| Vertex {
                    position: positions[index],
                    normal: normals[index],
                    uv: uvs[index],
                    tangent: tangents
                        .as_ref()
                        .map_or([0.0; 4], |tangents| tangents[index]),
                    color: [u8::MAX; 4],
                })
                .collect(),
            indices: indices.clone(),
        },
        None => flat_shaded(&positions, &uvs, &indices),
    };
    if !rounded && !influences.is_empty() {
        influences = indices.iter().map(|&at| influences[at as usize]).collect();
    }
    let morphs = reader
        .read_morph_targets()
        .map(|(moved, turned, _)| {
            let moved: Vec<[f32; 3]> =
                moved.map_or_else(|| vec![[0.0; 3]; count], Iterator::collect);
            if rounded {
                return MorphTarget {
                    positions: moved,
                    normals: turned.map(Iterator::collect).unwrap_or_default(),
                };
            }
            let shape: Vec<[f32; 3]> = positions
                .iter()
                .zip(&moved)
                .map(|(rest, by)| (Vec3::from(*rest) + Vec3::from(*by)).into())
                .collect();
            let (positions, normals) = flat_shaded(&shape, &uvs, &indices)
                .vertices
                .iter()
                .zip(&data.vertices)
                .map(|(to, from)| {
                    let position = Vec3::from(to.position) - Vec3::from(from.position);
                    let normal = Vec3::from(to.normal) - Vec3::from(from.normal);
                    (position.to_array(), normal.to_array())
                })
                .unzip();
            MorphTarget { positions, normals }
        })
        .collect();
    if let Some(colors) = colors {
        let source = |at: usize| if rounded { at } else { indices[at] as usize };
        for (at, vertex) in data.vertices.iter_mut().enumerate() {
            vertex.color = colors[source(at)];
        }
    }
    if tangents.is_none() || data.vertices.len() != count {
        gltf_tangents(&mut data);
    }
    if flipped {
        for triangle in data.indices.as_chunks_mut::<3>().0 {
            triangle.swap(1, 2);
        }
    }
    Ok(PrimitiveData {
        mesh: data,
        material: primitive.material().index(),
        influences,
        morphs,
    })
}

fn flat_shaded(positions: &[[f32; 3]], uvs: &[[f32; 2]], indices: &[u32]) -> MeshData {
    let mut vertices = Vec::with_capacity(indices.len());
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|index| Vec3::from(positions[index as usize]));
        let normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
        for &index in triangle {
            let index = index as usize;
            vertices.push(Vertex::new(
                Vec3::from(positions[index]),
                normal,
                Vec2::from(uvs[index]),
            ));
        }
    }
    MeshData {
        indices: (0..vertices.len() as u32).collect(),
        vertices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_and_fans_become_consistently_wound_triangles() {
        assert_eq!(
            triangle_list(Mode::TriangleStrip, vec![0, 1, 2, 3, 4]),
            Some(vec![0, 1, 2, 2, 1, 3, 2, 3, 4])
        );
        assert_eq!(
            triangle_list(Mode::TriangleFan, vec![0, 1, 2, 3]),
            Some(vec![0, 1, 2, 0, 2, 3])
        );
        assert_eq!(triangle_list(Mode::Lines, vec![0, 1]), None);
    }

    #[test]
    fn missing_normals_become_flat_faces() {
        let mesh = flat_shaded(
            &[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ],
            &[[0.0; 2]; 4],
            &[0, 1, 2, 2, 1, 3],
        );
        assert_eq!(mesh.vertices.len(), 6);
        assert_eq!(mesh.indices, [0, 1, 2, 3, 4, 5]);
        for vertex in &mesh.vertices {
            assert_eq!(vertex.normal, [0.0, 0.0, 1.0]);
        }
    }
}
