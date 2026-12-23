struct RcasParams {
    sharpness: f32,
    grain: f32,
    grain_size: f32,
    dither: f32,
    srgb_target: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

@group(1) @binding(0) var source: texture_2d<f32>;
@group(1) @binding(8) var<uniform> rcas: RcasParams;

const RCAS_LIMIT: f32 = 0.25 - 1.0 / 16.0;

fn rcas_luma(color: vec3f) -> f32 {
    return color.b * 0.5 + (color.r * 0.5 + color.g);
}

fn max3(v: vec3f) -> f32 {
    return max(v.x, max(v.y, v.z));
}

@fragment
fn rcas_sharpen(in: FullscreenOut) -> @location(0) vec4f {
    let b = textureSampleLevel(source, nearest_clamp, in.uv, 0.0, vec2i(0, -1)).rgb;
    let d = textureSampleLevel(source, nearest_clamp, in.uv, 0.0, vec2i(-1, 0)).rgb;
    let e = textureSampleLevel(source, nearest_clamp, in.uv, 0.0).rgb;
    let f = textureSampleLevel(source, nearest_clamp, in.uv, 0.0, vec2i(1, 0)).rgb;
    let h = textureSampleLevel(source, nearest_clamp, in.uv, 0.0, vec2i(0, 1)).rgb;
    let low = min(min(b, d), min(f, h));
    let high = max(max(b, d), max(f, h));
    let hit_min = low / max(4.0 * high, vec3f(1e-5));
    let hit_max = (vec3f(1.0) - high) / min(4.0 * low - 4.0, vec3f(-1e-5));
    let lobe_rgb = max(-hit_min, hit_max);
    var lobe = max(-RCAS_LIMIT, min(max3(lobe_rgb), 0.0)) * rcas.sharpness;
    let bl = rcas_luma(b);
    let dl = rcas_luma(d);
    let el = rcas_luma(e);
    let fl = rcas_luma(f);
    let hl = rcas_luma(h);
    let range = max(max(max(bl, dl), max(fl, hl)), el) - min(min(min(bl, dl), min(fl, hl)), el);
    let noise = clamp(abs(0.25 * (bl + dl + fl + hl) - el) / max(range, 1e-5), 0.0, 1.0);
    lobe *= 1.0 - 0.5 * noise;
    var encoded = clamp((lobe * (b + d + f + h) + e) / (4.0 * lobe + 1.0), vec3f(0.0), vec3f(1.0));
    encoded = apply_grain(encoded, in.position.xy, rcas.grain, rcas.grain_size);
    encoded += vec3f(triangular_noise(vec2u(in.position.xy), u32(frame.time.z)) * rcas.dither / 255.0);
    if (rcas.srgb_target == 1u) {
        return vec4f(srgb_decode(encoded), 1.0);
    }
    return vec4f(encoded, 1.0);
}
