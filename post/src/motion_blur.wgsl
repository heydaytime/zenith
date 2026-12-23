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

const MOVES_ALIKE: f32 = 0.1;

fn blur_coord(uv: vec2f) -> vec2i {
    return clamp(vec2i(uv * blur.depth_size), vec2i(0), vec2i(blur.depth_size) - 1);
}

fn half_motion(uv: vec2f) -> vec3f {
    let coord = blur_coord(uv);
    let depth = textureLoad(depth_source, coord, 0);
    let motion = motion_at(coord, (vec2f(coord) + 0.5) / blur.depth_size, depth);
    var half = motion.uv * blur.color_size * blur.shutter * 0.5;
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
    return clamp((1.05 * reach + 1e-3 - distance) / (0.1 * reach + 1e-3), 0.0, 1.0);
}

@fragment
fn motion_blur(in: FullscreenOut) -> @location(0) vec4f {
    let color = textureLoad(color_source, vec2i(in.position.xy), 0);
    let center = half_motion(in.uv);
    let reach = length(center.xy);
    if (reach < 0.5) {
        return color;
    }
    let streak = center.xy / blur.color_size;
    let before = half_motion(in.uv - streak).xy - center.xy;
    let after = half_motion(in.uv + streak).xy - center.xy;
    let together = max(dot(before, before), dot(after, after)) < reach * reach * MOVES_ALIKE * MOVES_ALIKE;
    let count = u32(blur.samples);
    let noise = fract(52.9829189 * fract(dot(in.position.xy, vec2f(0.06711056, 0.00583715)))) - 0.5;
    let extent = center.z * 0.03;
    var total = 1.0 / reach;
    var sum = color.rgb * total;
    for (var i = 0u; i < count; i++) {
        let t = mix(-1.0, 1.0, (f32(i) + 0.5 + noise) / f32(count));
        let uv = in.uv + streak * t;
        let distance = abs(t) * reach;
        var weight = 2.0 * cone(distance, reach) + 2.0;
        if (!together) {
            let other = half_motion(uv);
            let other_reach = length(other.xy);
            let front = clamp(1.0 - (other.z - center.z) / extent, 0.0, 1.0);
            let back = clamp(1.0 - (center.z - other.z) / extent, 0.0, 1.0);
            weight = front * cone(distance, other_reach) + back * cone(distance, reach)
                + cylinder(distance, other_reach) * cylinder(distance, reach) * 2.0;
        }
        sum += textureSampleLevel(color_source, linear_clamp, uv, 0.0).rgb * weight;
        total += weight;
    }
    return vec4f(sum / total, color.a);
}
