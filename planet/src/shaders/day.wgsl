@group(2) @binding(1) var day_texture: texture_2d<f32>;
@group(2) @binding(7) var page_sampler: sampler;
@group(2) @binding(8) var<storage, read> page_arrival: array<f32>;

const FLAG_STREAM: u32 = 16u;
const FLAG_TILES: u32 = 32u;
const DAY_ANISOTROPY: f32 = 4.0;
const DAY_BLEND_START: f32 = 0.6;

struct DaySample {
    color: vec3f,
    lod: f32,
}

fn day_lod(ddx: vec2f, ddy: vec2f) -> f32 {
    let finest = vt.coarse_tiles * vt.tile_px * exp2(vt.levels - 1.0);
    let gx = ddx * finest;
    let gy = ddy * finest;
    let x = dot(gx, gx);
    let y = dot(gy, gy);
    let major = max(x, y);
    let minor = min(x, y);
    return 0.5 * log2(max(max(major / (DAY_ANISOTROPY * DAY_ANISOTROPY), minor), 1e-20));
}

fn day_fallback(uv: vec2f, ddx: vec2f, ddy: vec2f) -> vec3f {
    let base = textureSampleGrad(vt_base, earth_sampler, uv, ddx, ddy);
    if (base.a >= 0.999) {
        return base.rgb;
    }
    let low = textureSampleGrad(day_texture, earth_sampler, uv, ddx, ddy).rgb;
    return base.rgb + (1.0 - base.a) * low;
}

fn day_cubic(layer: u32, page_uv: vec2f) -> vec3f {
    let size = vec2f(vt.page_px);
    let position = page_uv * size;
    let center = floor(position - 0.5) + 0.5;
    let f = position - center;
    let f2 = f * f;
    let f3 = f2 * f;
    let w0 = -0.5 * f3 + f2 - 0.5 * f;
    let w1 = 1.5 * f3 - 2.5 * f2 + 1.0;
    let w3 = 0.5 * f3 - 0.5 * f2;
    let w2 = 1.0 - w0 - w1 - w3;
    let w12 = w1 + w2;
    let t0 = (center - 1.0) / size;
    let t3 = (center + 2.0) / size;
    let t12 = (center + w2 / w12) / size;
    let a = w12.x * w0.y;
    let b = w0.x * w12.y;
    let c = w12.x * w12.y;
    let d = w3.x * w12.y;
    let e = w12.x * w3.y;
    let sum = textureSampleLevel(vt_pages, page_sampler, vec2f(t12.x, t0.y), layer, 0.0).rgb * a
        + textureSampleLevel(vt_pages, page_sampler, vec2f(t0.x, t12.y), layer, 0.0).rgb * b
        + textureSampleLevel(vt_pages, page_sampler, t12, layer, 0.0).rgb * c
        + textureSampleLevel(vt_pages, page_sampler, vec2f(t3.x, t12.y), layer, 0.0).rgb * d
        + textureSampleLevel(vt_pages, page_sampler, vec2f(t12.x, t3.y), layer, 0.0).rgb * e;
    return max(sum / (a + b + c + d + e), vec3f(0.0));
}

fn day_page(entry: u32, uv: vec2f, ddx: vec2f, ddy: vec2f, lod: f32) -> vec3f {
    let level = f32(entry >> 16u);
    let layer = entry & 0xffffu;
    let tiles = vt.coarse_tiles * exp2(level);
    let cell = uv * tiles;
    let local = cell - floor(cell);
    let scale = tiles * vt.tile_px / vt.page_px;
    let page_uv = (vec2f(vt.border) + local * vt.tile_px) / vt.page_px;
    let page_lod = lod - (vt.levels - 1.0 - level);
    let cubic = 1.0 - smoothstep(-0.5, 0.25, page_lod);
    var color = vec3f(0.0);
    if (cubic < 1.0) {
        color = textureSampleGrad(vt_pages, page_sampler, page_uv, layer, ddx * scale, ddy * scale).rgb;
    }
    if (cubic > 0.0) {
        color = mix(color, day_cubic(layer, page_uv), cubic);
    }
    return color;
}

fn day_coarser(uv: vec2f, level: i32, ddx: vec2f, ddy: vec2f, lod: f32) -> vec3f {
    if (level < 0) {
        return day_fallback(uv, ddx, ddy);
    }
    let entry = vt_entry(uv, level);
    if (entry == VT_NO_PAGE) {
        return day_fallback(uv, ddx, ddy);
    }
    return day_page(entry, uv, ddx, ddy, lod);
}

fn day_streamed(uv_in: vec2f, ddx: vec2f, ddy: vec2f) -> DaySample {
    let uv = vt_wrap(uv_in);
    let lod = day_lod(ddx, ddy);
    var sample: DaySample;
    sample.lod = lod;
    let finest = i32(vt.levels) - 1;
    if (lod >= f32(finest) + vt.mips - 1.0) {
        sample.color = day_fallback(uv, ddx, ddy);
        return sample;
    }
    let step = clamp(i32(floor(lod)), 0, finest);
    let level = finest - step;
    let entry = vt_entry(uv, level);
    if (entry == VT_NO_PAGE) {
        sample.color = day_fallback(uv, ddx, ddy);
        return sample;
    }
    let page_level = i32(entry >> 16u);
    var coarser = 1.0 - clamp((view.stream.x - page_arrival[entry & 0xffffu]) / view.stream.y, 0.0, 1.0);
    if (page_level == level && level > 0) {
        coarser = max(coarser, smoothstep(DAY_BLEND_START, 1.0, lod - f32(step)));
    }
    sample.color = day_page(entry, uv, ddx, ddy, lod);
    if (coarser > 0.0) {
        sample.color = mix(sample.color, day_coarser(uv, page_level - 1, ddx, ddy, lod), coarser);
    }
    if (has_flag(FLAG_TILES)) {
        sample.color = vt_debug_tint(vec4f(sample.color, 1.0), uv, level, ddx, ddy).rgb;
    }
    return sample;
}

fn day_color(uv: vec2f, ddx: vec2f, ddy: vec2f) -> DaySample {
    if (has_flag(FLAG_STREAM)) {
        return day_streamed(uv, ddx, ddy);
    }
    var sample: DaySample;
    sample.color = textureSampleGrad(day_texture, earth_sampler, uv, ddx, ddy).rgb;
    sample.lod = day_lod(ddx, ddy);
    return sample;
}
