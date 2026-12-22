struct VtParams {
    coarse_tiles: vec2f,
    tile_px: f32,
    border: f32,
    page_px: f32,
    levels: f32,
    mips: f32,
    flags: u32,
    base_size: vec2f,
    blend_start: f32,
    pad: f32,
}

@group(VT_GROUP) @binding(0) var vt_pages: texture_2d_array<f32>;
@group(VT_GROUP) @binding(1) var vt_table: texture_2d<u32>;
@group(VT_GROUP) @binding(2) var vt_base: texture_2d<f32>;
@group(VT_GROUP) @binding(3) var vt_page_sampler: sampler;
@group(VT_GROUP) @binding(4) var vt_base_sampler: sampler;
@group(VT_GROUP) @binding(5) var<uniform> vt: VtParams;

const VT_NO_PAGE: u32 = 0xffffffffu;
const VT_BLEND: u32 = 1u;
const VT_DEBUG: u32 = 2u;

fn vt_lod(ddx: vec2f, ddy: vec2f) -> f32 {
    let finest = vt.coarse_tiles * vt.tile_px * exp2(vt.levels - 1.0);
    let gx = ddx * finest;
    let gy = ddy * finest;
    return 0.5 * log2(max(max(dot(gx, gx), dot(gy, gy)), 1e-20));
}

fn vt_wrap(uv: vec2f) -> vec2f {
    return vec2f(fract(uv.x), clamp(uv.y, 0.0, 0.99999994));
}

fn vt_entry(uv: vec2f, level: i32) -> u32 {
    let tiles = vt.coarse_tiles * exp2(f32(level));
    let tile = min(vec2u(uv * tiles), vec2u(tiles) - vec2u(1u));
    return textureLoad(vt_table, tile, i32(vt.levels) - 1 - level).r;
}

fn vt_base_sample(uv: vec2f, ddx: vec2f, ddy: vec2f) -> vec4f {
    return textureSampleGrad(vt_base, vt_base_sampler, uv, ddx, ddy);
}

fn vt_page_sample(entry: u32, uv: vec2f, ddx: vec2f, ddy: vec2f) -> vec4f {
    let tiles = vt.coarse_tiles * exp2(f32(entry >> 16u));
    let cell = uv * tiles;
    let local = cell - floor(cell);
    let scale = tiles * vt.tile_px / vt.page_px;
    let page_uv = (vec2f(vt.border) + local * vt.tile_px) / vt.page_px;
    return textureSampleGrad(vt_pages, vt_page_sampler, page_uv, entry & 0xffffu, ddx * scale, ddy * scale);
}

fn vt_level_sample(uv: vec2f, level: i32, ddx: vec2f, ddy: vec2f) -> vec4f {
    let entry = vt_entry(uv, level);
    if (entry == VT_NO_PAGE) {
        return vt_base_sample(uv, ddx, ddy);
    }
    return vt_page_sample(entry, uv, ddx, ddy);
}

fn vt_debug_tint(color: vec4f, uv: vec2f, level: i32, ddx: vec2f, ddy: vec2f) -> vec4f {
    let entry = vt_entry(uv, level);
    if (entry == VT_NO_PAGE) {
        return vec4f(mix(color.rgb, vec3f(0.8, 0.0, 0.8), 0.45), color.a);
    }
    let page_level = f32(entry >> 16u);
    let hue = page_level / max(vt.levels, 1.0) * 6.0;
    let tint = clamp(abs(fract(vec3f(hue, hue + 4.0, hue + 2.0) / 6.0) * 6.0 - 3.0) - 1.0, vec3f(0.0), vec3f(1.0));
    let tiles = vt.coarse_tiles * exp2(page_level);
    let cell = uv * tiles;
    let local = cell - floor(cell);
    let pixel = max(length(ddx * tiles), length(ddy * tiles));
    let edge = min(min(local.x, local.y), min(1.0 - local.x, 1.0 - local.y));
    let line = 1.0 - smoothstep(pixel, 2.0 * pixel, edge);
    return vec4f(mix(mix(color.rgb, tint, 0.35), tint, line), color.a);
}

fn vt_sample(uv_in: vec2f, ddx: vec2f, ddy: vec2f) -> vec4f {
    let uv = vt_wrap(uv_in);
    let finest = i32(vt.levels) - 1;
    let coarser = max(vt_lod(ddx, ddy), 0.0);
    if (coarser >= f32(finest) + vt.mips - 1.0) {
        return vt_base_sample(uv, ddx, ddy);
    }
    let step = min(i32(floor(coarser)), finest);
    let level = finest - step;
    var color = vt_level_sample(uv, level, ddx, ddy);
    if ((vt.flags & VT_BLEND) != 0u && level > 0) {
        let t = smoothstep(vt.blend_start, 1.0, coarser - f32(step));
        if (t > 0.0) {
            color = mix(color, vt_level_sample(uv, level - 1, ddx, ddy), t);
        }
    }
    if ((vt.flags & VT_DEBUG) != 0u) {
        color = vt_debug_tint(color, uv, level, ddx, ddy);
    }
    return color;
}
