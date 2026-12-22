@group(1) @binding(0) var source: texture_2d_array<f32>;
@group(1) @binding(1) var destination: texture_storage_2d_array<rgba16float, write>;
@group(1) @binding(2) var<uniform> params: BakeParams;

@compute @workgroup_size(8, 8, 1)
fn downsample(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= params.face_size || id.y >= params.face_size) {
        return;
    }
    let base = vec2i(id.xy) * 2;
    let layer = i32(id.z);
    let sum = textureLoad(source, base, layer, 0)
        + textureLoad(source, base + vec2i(1, 0), layer, 0)
        + textureLoad(source, base + vec2i(0, 1), layer, 0)
        + textureLoad(source, base + vec2i(1, 1), layer, 0);
    textureStore(destination, id.xy, id.z, vec4f(sum.rgb * 0.25, 1.0));
}
