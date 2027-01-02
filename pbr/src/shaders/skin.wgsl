struct Influence {
    vertex: u32,
    joints_low: u32,
    joints_high: u32,
    weights_low: u32,
    weights_high: u32,
}

struct Skinned {
    influence: u32,
    joints: u32,
}

struct Affine {
    row0: vec4f,
    row1: vec4f,
    row2: vec4f,
}

const STRIDE: u32 = 13u;

@group(1) @binding(0) var<storage, read_write> vertices: array<u32>;
@group(1) @binding(1) var<storage, read> influences: array<Influence>;
@group(1) @binding(2) var<storage, read> skinned: array<Skinned>;
@group(1) @binding(3) var<storage, read> joints: array<Affine>;
@group(1) @binding(4) var<storage, read_write> previous_positions: array<vec4f>;
@group(1) @binding(5) var<uniform> count: vec4u;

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
fn skin(@builtin(global_invocation_id) id: vec3u) {
    let slot = id.x;
    if (slot >= count.x) {
        return;
    }
    let base = skinned[slot].joints;
    let index = skinned[slot].influence;
    let low = influences[index].joints_low;
    let high = influences[index].joints_high;
    let bones = vec4u(low & 0xffffu, low >> 16u, high & 0xffffu, high >> 16u);
    let weights = vec4f(unpack2x16unorm(influences[index].weights_low), unpack2x16unorm(influences[index].weights_high));
    var row0 = vec4f(0.0);
    var row1 = vec4f(0.0);
    var row2 = vec4f(0.0);
    for (var bone = 0u; bone < 4u; bone++) {
        let weight = weights[bone];
        if (weight > 0.0) {
            let joint = base + bones[bone];
            row0 += joints[joint].row0 * weight;
            row1 += joints[joint].row1 * weight;
            row2 += joints[joint].row2 * weight;
        }
    }
    let total = max(weights.x + weights.y + weights.z + weights.w, 1e-6);
    row0 /= total;
    row1 /= total;
    row2 /= total;
    let source = influences[index].vertex * STRIDE;
    let out = slot * STRIDE;
    let rest = vec4f(read_vec3(source), 1.0);
    let position = vec3f(dot(row0, rest), dot(row1, rest), dot(row2, rest));
    let normal = read_vec3(source + 3u);
    let cofactor_x = cross(row1.xyz, row2.xyz);
    let cofactor_y = cross(row2.xyz, row0.xyz);
    let cofactor_z = cross(row0.xyz, row1.xyz);
    let turned = vec3f(dot(cofactor_x, normal), dot(cofactor_y, normal), dot(cofactor_z, normal));
    let tangent = read_vec3(source + 8u);
    let swept = vec3f(dot(row0.xyz, tangent), dot(row1.xyz, tangent), dot(row2.xyz, tangent));
    let settled = previous_positions[slot].w > 0.0;
    previous_positions[slot] = vec4f(select(position, read_vec3(out), settled), 1.0);
    write_vec3(out, position);
    write_vec3(out + 3u, unit_or(turned, normal));
    vertices[out + 6u] = vertices[source + 6u];
    vertices[out + 7u] = vertices[source + 7u];
    write_vec3(out + 8u, unit_or(swept, tangent));
    vertices[out + 11u] = vertices[source + 11u];
    vertices[out + 12u] = vertices[source + 12u];
}
