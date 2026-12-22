@group(1) @binding(0) var source: texture_2d<u32>;
@group(1) @binding(1) var destination: texture_storage_2d_array<rgba16float, write>;
@group(1) @binding(2) var<uniform> params: BakeParams;

fn rgbe(texel: vec4u) -> vec3f {
    if (texel.a == 0u) {
        return vec3f(0.0);
    }
    return vec3f(texel.rgb) * exp2(f32(texel.a) - 136.0);
}

fn load_wrapped(pixel: vec2i, size: vec2i) -> vec3f {
    let x = ((pixel.x % size.x) + size.x) % size.x;
    let y = clamp(pixel.y, 0, size.y - 1);
    return rgbe(textureLoad(source, vec2i(x, y), 0));
}

fn equirect(direction: vec3f, size: vec2i) -> vec3f {
    let u = atan2(direction.x, -direction.z) / TAU + 0.5;
    let v = acos(clamp(direction.y, -1.0, 1.0)) / PI;
    let position = vec2f(u, v) * vec2f(size) - 0.5;
    let base = floor(position);
    let f = position - base;
    let i = vec2i(base);
    let top = mix(load_wrapped(i, size), load_wrapped(i + vec2i(1, 0), size), f.x);
    let bottom = mix(load_wrapped(i + vec2i(0, 1), size), load_wrapped(i + vec2i(1, 1), size), f.x);
    return mix(top, bottom, f.y);
}

@compute @workgroup_size(8, 8, 1)
fn convert(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= params.face_size || id.y >= params.face_size) {
        return;
    }
    let size = vec2i(textureDimensions(source));
    var color = vec3f(0.0);
    for (var sample = 0u; sample < 4u; sample++) {
        let offset = vec2f(f32(sample & 1u), f32(sample >> 1u)) * 0.5 + 0.25;
        let uv = (vec2f(id.xy) + offset) / f32(params.face_size);
        color += equirect(cube_direction(id.z, uv), size);
    }
    textureStore(destination, id.xy, id.z, vec4f(min(color * 0.25, vec3f(65000.0)), 1.0));
}
