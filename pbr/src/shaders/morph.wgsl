struct Morph {
    rest: u32,
    out: u32,
    count: u32,
    pad: u32,
}

struct Delta {
    target_and_z: u32,
    normal_xy: u32,
    x: f32,
    y: f32,
    z: f32,
}

const STRIDE: u32 = 13u;

@group(1) @binding(0) var<storage, read_write> vertices: array<u32>;
@group(1) @binding(1) var<storage, read_write> previous_positions: array<vec4f>;
@group(1) @binding(2) var<storage, read> starts: array<u32>;
@group(1) @binding(3) var<storage, read> deltas: array<Delta>;
@group(1) @binding(4) var<storage, read> weights: array<f32>;
@group(1) @binding(5) var<uniform> shape: Morph;

fn read_vec3(at: u32) -> vec3f {
    return vec3f(bitcast<f32>(vertices[at]), bitcast<f32>(vertices[at + 1u]), bitcast<f32>(vertices[at + 2u]));
}

fn write_vec3(at: u32, value: vec3f) {
    vertices[at] = bitcast<u32>(value.x);
    vertices[at + 1u] = bitcast<u32>(value.y);
    vertices[at + 2u] = bitcast<u32>(value.z);
}

fn unit_or(value: vec3f, fallback: vec3f) -> vec3f {
    let squared = dot(value, value);
    return select(fallback, value * inverseSqrt(max(squared, 1e-30)), squared > 1e-20);
}

@compute @workgroup_size(64)
fn morph(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= shape.count) {
        return;
    }
    let source = (shape.rest + id.x) * STRIDE;
    let slot = shape.out + id.x;
    let out = slot * STRIDE;
    var position = read_vec3(source);
    let rest_normal = read_vec3(source + 3u);
    var normal = rest_normal;
    for (var at = starts[id.x]; at < starts[id.x + 1u]; at++) {
        let weight = weights[deltas[at].target_and_z & 0xffffu];
        if (weight != 0.0) {
            position += weight * vec3f(deltas[at].x, deltas[at].y, deltas[at].z);
            let z = unpack2x16snorm(deltas[at].target_and_z).y;
            normal += weight * 2.0 * vec3f(unpack2x16snorm(deltas[at].normal_xy), z);
        }
    }
    normal = unit_or(normal, rest_normal);
    let tangent = read_vec3(source + 8u);
    let settled = previous_positions[slot].w > 0.0;
    previous_positions[slot] = vec4f(select(position, read_vec3(out), settled), 1.0);
    write_vec3(out, position);
    write_vec3(out + 3u, normal);
    vertices[out + 6u] = vertices[source + 6u];
    vertices[out + 7u] = vertices[source + 7u];
    write_vec3(out + 8u, unit_or(tangent - normal * dot(normal, tangent), tangent));
    vertices[out + 11u] = vertices[source + 11u];
    vertices[out + 12u] = vertices[source + 12u];
}
