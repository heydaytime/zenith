struct DofParams {
    lens: f32,
    focus: f32,
    image_height: f32,
    max_radius: f32,
    rotation: f32,
    pad0: f32,
    pad1: f32,
    pad2: f32,
    full_size: vec2f,
    depth_size: vec2f,
}

@group(1) @binding(8) var<uniform> params: DofParams;

const DOF_TILE: i32 = 16;

fn coc_radius(depth_value: f32) -> f32 {
    let near = frame.position.w;
    let diameter = params.lens * params.image_height * 0.5 * frame.proj[1][1]
        * (1.0 - params.focus * depth_value / near);
    return clamp(diameter * 0.5, -params.max_radius, params.max_radius);
}

fn depth_texel(uv: vec2f) -> vec2i {
    let size = vec2i(params.depth_size);
    return clamp(vec2i(uv * params.depth_size), vec2i(0), size - vec2i(1));
}

fn aperture_axis(index: f32) -> vec2f {
    let angle = 1.5707963 + params.rotation + index * 2.0943951;
    return vec2f(cos(angle), sin(angle));
}

fn sweep(layer: texture_2d<f32>, uv: vec2f, reach: vec2f, count: u32) -> vec4f {
    var sum = vec4f(0.0);
    for (var k = 0u; k < count; k++) {
        let t = (f32(k) + 0.5) / f32(count);
        sum += textureSampleLevel(layer, linear_clamp, uv + reach * t, 0.0);
    }
    return sum / f32(count);
}
