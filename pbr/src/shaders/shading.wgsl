struct Shading {
    sun_direction: vec4f,
    sun_color: vec4f,
    cascades: array<mat4x4f, 4>,
    splits: vec4f,
    texels: vec4f,
    shadow: vec4f,
    environment: vec4f,
    rotation: vec4f,
    fog_color: vec4f,
    fog_params: vec4f,
    cluster_depth: vec4f,
    grid: vec4u,
    counts: vec4u,
    atmosphere: vec4f,
    trace: vec4f,
    backdrop: vec4f,
}

struct Light {
    position: vec3f,
    radius: f32,
    color: vec3f,
    source_radius: f32,
}

fn rotate_environment(direction: vec3f, rotation: vec4f) -> vec3f {
    return vec3f(
        rotation.x * direction.x - rotation.y * direction.z,
        direction.y,
        rotation.y * direction.x + rotation.x * direction.z,
    );
}

fn cluster_slice(view_depth: f32, depth: vec4f, slices: u32) -> u32 {
    let slice = floor(log2(max(view_depth, depth.z)) * depth.x + depth.y);
    return min(u32(max(slice, 0.0)), slices - 1u);
}
