struct BlurParams {
    shutter: f32,
    max_px: f32,
    samples: f32,
    pad: f32,
    color_size: vec2f,
    depth_size: vec2f,
}

@group(1) @binding(0) var color_source: texture_2d<f32>;
@group(1) @binding(1) var depth_source: texture_depth_2d;
@group(1) @binding(8) var<uniform> blur: BlurParams;

fn blur_coord(uv: vec2f) -> vec2i {
    return clamp(vec2i(uv * blur.depth_size), vec2i(0), vec2i(blur.depth_size) - 1);
}

fn camera_motion(coord: vec2i, depth: f32) -> vec2f {
    let texel_uv = (vec2f(coord) + 0.5) / blur.depth_size;
    let ndc = vec2f(texel_uv.x * 2.0 - 1.0, 1.0 - texel_uv.y * 2.0);
    let world = frame.inv_view_proj * vec4f(ndc, depth, 1.0);
    let previous = frame.prev_view_proj * world;
    if (previous.w <= 1e-6 * abs(world.w)) {
        return vec2f(0.0);
    }
    let prev_ndc = previous.xy / previous.w;
    let prev_uv = vec2f(prev_ndc.x * 0.5 + 0.5, 0.5 - prev_ndc.y * 0.5);
    let jitter_uv = frame.jitter.xy * vec2f(0.5, -0.5);
    return texel_uv - jitter_uv - prev_uv;
}

fn half_motion(uv: vec2f) -> vec3f {
    let coord = blur_coord(uv);
    let depth = textureLoad(depth_source, coord, 0);
    var motion = object_motion(coord);
    if (motion.x == 0.0 && motion.y == 0.0) {
        motion = camera_motion(coord, depth);
    }
    var half = motion * blur.color_size * blur.shutter * 0.5;
    let reach = length(half);
    if (reach > blur.max_px) {
        half *= blur.max_px / reach;
    }
    return vec3f(half, frame.position.w / max(depth, 1e-7));
}

fn cone(distance: f32, reach: f32) -> f32 {
    return clamp(1.0 - distance / max(reach, 1e-3), 0.0, 1.0);
}

fn cylinder(distance: f32, reach: f32) -> f32 {
    return 1.0 - smoothstep(0.95 * reach, 1.05 * reach + 1e-3, distance);
}

@fragment
fn motion_blur(in: FullscreenOut) -> @location(0) vec4f {
    let pixel = vec2i(in.position.xy);
    let color = textureLoad(color_source, pixel, 0);
    let center = half_motion(in.position.xy / blur.color_size);
    let reach = length(center.xy);
    if (reach < 0.5) {
        return color;
    }
    let count = max(u32(blur.samples), 2u);
    let noise = fract(52.9829189 * fract(dot(in.position.xy, vec2f(0.06711056, 0.00583715)))) - 0.5;
    let extent = center.z * 0.03;
    var total = 1.0 / reach;
    var sum = color.rgb * total;
    for (var i = 0u; i < count; i++) {
        let t = mix(-1.0, 1.0, (f32(i) + 0.5 + noise) / f32(count));
        let offset = center.xy * t;
        let position = in.position.xy + offset;
        let other = half_motion(position / blur.color_size);
        let distance = length(offset);
        let other_reach = length(other.xy);
        let front = clamp(1.0 - (other.z - center.z) / extent, 0.0, 1.0);
        let back = clamp(1.0 - (center.z - other.z) / extent, 0.0, 1.0);
        let weight = front * cone(distance, other_reach) + back * cone(distance, reach)
            + cylinder(distance, other_reach) * cylinder(distance, reach) * 2.0;
        let tap = clamp(vec2i(position), vec2i(0), vec2i(blur.color_size) - 1);
        sum += textureLoad(color_source, tap, 0).rgb * weight;
        total += weight;
    }
    return vec4f(sum / total, color.a);
}
