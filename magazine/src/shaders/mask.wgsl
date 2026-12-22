struct MaskParams {
    search_taps: u32,
    filter_taps: u32,
    step: i32,
    pad: u32,
}

@group(2) @binding(0) var shadow_map: texture_depth_2d;
@group(2) @binding(1) var shadow_compare: sampler_comparison;
@group(2) @binding(2) var scene_depth: texture_depth_2d;
@group(2) @binding(3) var<uniform> mask: MaskParams;

const NO_SURFACE: f32 = 65000.0;

fn surface_at(pixel: vec2i) -> vec4f {
    let size = vec2i(textureDimensions(scene_depth));
    let clamped = clamp(pixel, vec2i(0), size - 1);
    let depth = textureLoad(scene_depth, clamped, 0);
    let uv = (vec2f(clamped) + 0.5) / vec2f(size);
    let position = frame.inv_view_proj * vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, max(depth, 1e-7), 1.0);
    return vec4f(position.xyz / position.w, depth);
}

fn nearer(center: vec3f, a: vec3f, b: vec3f) -> vec3f {
    return select(center - a, b - center, length(b - center) < length(center - a));
}

@fragment
fn shadow_mask(in: FullscreenOut) -> @location(0) vec4f {
    let pixel = vec2i(in.position.xy) * mask.step + vec2i(mask.step / 2);
    let center = surface_at(pixel);
    if (center.w <= 0.0) {
        return vec4f(1.0, NO_SURFACE, 0.0, 0.0);
    }
    let world = center.xyz;
    let distance = frame.position.w / center.w;
    let key = key_light(world);
    if (!key_lit(key)) {
        return vec4f(1.0, distance, 0.0, 0.0);
    }
    let dx = nearer(world, surface_at(pixel - vec2i(1, 0)).xyz, surface_at(pixel + vec2i(1, 0)).xyz);
    let dy = nearer(world, surface_at(pixel - vec2i(0, 1)).xyz, surface_at(pixel + vec2i(0, 1)).xyz);
    var normal = normalize(cross(dx, dy));
    normal = select(normal, -normal, dot(normal, frame.position.xyz - world) < 0.0);
    let toward_light = select(-normal, normal, dot(normal, key.direction) >= 0.0);
    let p = in.position.xy + 5.588238 * (frame.time.z % 64.0);
    let noise = fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
    let shadow = soft_shadow(world, toward_light, noise, mask.search_taps, mask.filter_taps);
    return vec4f(shadow, distance, 0.0, 0.0);
}
