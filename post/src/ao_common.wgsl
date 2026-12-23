struct AoParams {
    radius: f32,
    falloff: f32,
    power: f32,
    max_radius_px: f32,
    slices: f32,
    steps: f32,
    pad0: f32,
    pad1: f32,
    full_size: vec2f,
    half_size: vec2f,
}

@group(1) @binding(8) var<uniform> ao: AoParams;

fn ao_distance(depth: f32) -> f32 {
    return frame.position.w / max(depth, 1e-7);
}

fn ao_view_position(pixel: vec2f, distance: f32) -> vec3f {
    let uv = pixel / ao.full_size;
    let ndc = vec2f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let lens = vec2f(frame.proj[2][0], frame.proj[2][1]);
    let scale = vec2f(frame.proj[0][0], frame.proj[1][1]);
    return vec3f((ndc + lens) * distance / scale, -distance);
}

fn pixel_of_block(block: vec2i) -> vec2i {
    return min(block * 4 + (block.yx & vec2i(3)), vec2i(ao.full_size) - 1);
}
