use std::path::PathBuf;

use zenith_core::glam::Vec3;
use zenith_gltf::{GltfError, ImageSource, ModelData, Pose, parse_document, resolve_buffers};
use zenith_pbr::material::Glass;

const TRIANGLE: &str = "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAABAAIAAAA=";

fn document(material: &str, required: &str, nodes: &str) -> String {
    format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "extensionsUsed": [{required}],
  "extensionsRequired": [{required}],
  "buffers": [{{"byteLength": 44, "uri": "{TRIANGLE}"}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
    {{"buffer": 0, "byteOffset": 36, "byteLength": 6}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]}},
    {{"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}}
  ],
  "images": [{{"uri": "textures/base color.png"}}],
  "textures": [{{"source": 0}}],
  "materials": [{material}],
  "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "indices": 1, "material": 0}}]}}],
  "nodes": {nodes},
  "scenes": [{{"nodes": [0]}}],
  "scene": 0
}}"#
    )
}

const OPAQUE: &str = r#"{"pbrMetallicRoughness": {"baseColorFactor": [0.5, 0.25, 1, 1], "baseColorTexture": {"index": 0}, "metallicFactor": 0.2, "roughnessFactor": 0.7}, "emissiveFactor": [1, 0.5, 0], "extensions": {"KHR_materials_emissive_strength": {"emissiveStrength": 4}}, "alphaMode": "MASK", "alphaCutoff": 0.3, "doubleSided": true}"#;
const MIRRORED: &str =
    r#"[{"scale": [-1, 1, 1], "children": [1]}, {"translation": [0, 0, 2], "mesh": 0}]"#;

fn build(json: &str) -> Result<ModelData, GltfError> {
    let path = "models/triangle/triangle.gltf";
    let mut gltf = parse_document(path, json.as_bytes())?;
    let buffers = resolve_buffers(path, &mut gltf, &mut |_| unreachable_buffer())?;
    ModelData::build(path, &gltf.document, &buffers)
}

fn unreachable_buffer() -> Result<Vec<u8>, GltfError> {
    Err(GltfError::MissingBlob {
        path: "no external buffers in this document".to_owned(),
    })
}

#[test]
fn hierarchy_materials_and_mirroring_survive_parsing() {
    let model = build(&document(
        OPAQUE,
        r#""KHR_materials_emissive_strength""#,
        MIRRORED,
    ))
    .unwrap();
    assert_eq!(model.primitives.len(), 1);
    assert_eq!(model.draws.len(), 1);
    let draw = model.draws[0];
    assert_eq!(
        Vec3::from(draw.transform.translation),
        Vec3::new(0.0, 0.0, 2.0)
    );
    assert!(draw.transform.matrix3.determinant() < 0.0);
    let mesh = &model.primitives[0].mesh;
    assert_eq!(mesh.vertices.len(), 3);
    assert_eq!(mesh.indices, [0, 2, 1]);
    for vertex in &mesh.vertices {
        assert_eq!(vertex.normal, [0.0, 0.0, 1.0]);
        assert_eq!(vertex.tangent[3].abs(), 1.0);
    }
    assert_eq!(model.primitives[0].material, Some(0));
    let material = &model.materials[0];
    assert_eq!(material.desc.base_color, [0.5, 0.25, 1.0, 1.0]);
    assert_eq!(material.desc.metallic, 0.2);
    assert_eq!(material.desc.roughness, 0.7);
    assert_eq!(material.desc.emissive, [1.0, 0.5, 0.0]);
    assert_eq!(material.desc.emissive_strength, 4.0);
    assert_eq!(
        material.desc.alpha,
        zenith_pbr::material::AlphaMode::Mask(0.3)
    );
    assert!(material.desc.double_sided);
    assert_eq!(material.images, [Some(0), None, None, None, None]);
    assert_eq!(
        model.images[0].source,
        ImageSource::External("models/triangle/textures/base color.png".to_owned())
    );
}

#[test]
fn unsupported_features_fail_with_the_reason() {
    let second_set =
        r#"{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0, "texCoord": 1}}}"#;
    let error = build(&document(second_set, "", r#"[{"mesh": 0}]"#)).unwrap_err();
    assert!(
        matches!(error, GltfError::TexCoordSet { set: 1, .. }),
        "{error}"
    );

    let error = build(&document(
        OPAQUE,
        r#""KHR_draco_mesh_compression""#,
        r#"[{"mesh": 0}]"#,
    ))
    .unwrap_err();
    assert!(
        matches!(&error, GltfError::Parse { message, .. } if message.contains("KHR_draco_mesh_compression")),
        "{error}"
    );
}

fn helmet() -> Result<Vec<u8>, String> {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assets/cache/models/DamagedHelmet.glb");
    std::fs::read(&path).map_err(|error| {
        format!(
            "{} is missing ({error}); run `bun tools/bootstrap.ts` in the Zenith folder to fetch it",
            path.display()
        )
    })
}

#[test]
fn damaged_helmet_parses_into_one_textured_primitive() -> Result<(), Box<dyn std::error::Error>> {
    let path = "cache/models/DamagedHelmet.glb";
    let mut gltf = parse_document(path, &helmet()?)?;
    let buffers = resolve_buffers(path, &mut gltf, &mut |_| unreachable_buffer())?;
    let model = ModelData::build(path, &gltf.document, &buffers)?;
    assert_eq!(model.primitives.len(), 1);
    assert_eq!(model.draws.len(), 1);
    let mesh = &model.primitives[0].mesh;
    assert_eq!(mesh.vertices.len(), 14_556);
    assert_eq!(mesh.indices.len(), 46_356);
    let material = &model.materials[0];
    assert!(material.images.iter().all(Option::is_some));
    assert_eq!(model.images.len(), 5);
    for image in &model.images {
        assert!(
            matches!(&image.source, ImageSource::Embedded { bytes, mime } if mime == "image/jpeg" && bytes.starts_with(&[0xff, 0xd8])),
            "{} should be an embedded JPEG",
            image.label
        );
    }
    Ok(())
}

#[test]
fn glass_keeps_its_refraction_and_the_color_of_its_depth() {
    let bottle = r#"{"extensions": {"KHR_materials_transmission": {"transmissionFactor": 0.9}, "KHR_materials_ior": {"ior": 1.4}, "KHR_materials_volume": {"thicknessFactor": 0.2, "attenuationDistance": 3, "attenuationColor": [0.5, 1, 0.25]}}}"#;
    let pane = r#"{"extensions": {"KHR_materials_transmission": {"transmissionFactor": 1}}}"#;
    let used = r#""KHR_materials_transmission", "KHR_materials_ior", "KHR_materials_volume""#;
    let read = |material| {
        let json = document(material, used, MIRRORED).replace(
            &format!(r#""extensionsRequired": [{used}]"#),
            r#""extensionsRequired": []"#,
        );
        build(&json).unwrap().materials[0].desc.glass
    };
    assert_eq!(
        read(bottle),
        Some(Glass {
            share: 0.9,
            ior: 1.4,
            thickness: 0.2,
            depth_color: [0.5, 1.0, 0.25],
            color_depth: 3.0,
            blended: false,
        })
    );
    let pane = read(pane).unwrap();
    assert_eq!((pane.ior, pane.thickness), (1.5, 0.0));
    assert!(pane.color_depth.is_infinite());
    assert_eq!(read("{}"), None);
}

#[test]
fn morph_targets_and_their_clip_survive_parsing() {
    let json = document("{}", "", r#"[{"mesh": 0}]"#)
        .replace(
            r#""material": 0}"#,
            r#""material": 0, "targets": [{"POSITION": 0}]}"#,
        )
        .replace(
            r#""type": "SCALAR"}"#,
            r#""type": "SCALAR"},
    {"bufferView": 0, "byteOffset": 8, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]},
    {"bufferView": 0, "byteOffset": 12, "componentType": 5126, "count": 2, "type": "SCALAR"}"#,
        )
        .replace(
            r#""scene": 0"#,
            r#""scene": 0,
  "animations": [{"channels": [{"sampler": 0, "target": {"node": 0, "path": "weights"}}], "samplers": [{"input": 2, "output": 3}]}]"#,
        );
    let model = build(&json).unwrap();
    let shape = &model.primitives[0];
    assert_eq!(shape.morphs.len(), 1);
    let moved: Vec<[f32; 3]> = shape.mesh.vertices.iter().map(|v| v.position).collect();
    assert_eq!(shape.morphs[0].positions, moved);
    assert_eq!(model.nodes[0].weights, [0.0]);
    let mut pose = Pose::rest(&model.nodes);
    model.clips[0].apply(0.25, &mut pose);
    assert_eq!(pose.weights, [[0.75]]);
}
