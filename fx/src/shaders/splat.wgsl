struct FxDraw {
    vertices: atomic<u32>,
    instances: u32,
    first_vertex: u32,
    first_instance: u32,
}

const FX_SPRITE_AREA: f32 = 1.0471976;

@group(2) @binding(3) var<storage, read_write> large: array<u32>;
@group(2) @binding(4) var<storage, read_write> draw: FxDraw;
@group(3) @binding(0) var<storage, read_write> accumulation: array<atomic<i32>>;
@group(3) @binding(1) var<uniform> splat: FxSplat;

fn fx_deposit(level: u32, pixel: vec2i, flux: vec3f) {
    if (any(pixel < vec2i(0)) || any(pixel >= vec2i(splat.levels[level].xy))) {
        return;
    }
    let fixed = vec3i(round(flux * splat.scale.x));
    let base = fx_level_index(level, vec2u(pixel));
    if (fixed.x != 0) {
        atomicAdd(&accumulation[base], fixed.x);
    }
    if (fixed.y != 0) {
        atomicAdd(&accumulation[base + 1u], fixed.y);
    }
    if (fixed.z != 0) {
        atomicAdd(&accumulation[base + 2u], fixed.z);
    }
}

fn fx_bilinear(level: u32, uv: vec2f, flux: vec3f) {
    let pixel = uv * vec2f(splat.levels[level].xy) - 0.5;
    let corner = floor(pixel);
    let f = pixel - corner;
    let origin = vec2i(corner);
    fx_deposit(level, origin, flux * ((1.0 - f.x) * (1.0 - f.y)));
    fx_deposit(level, origin + vec2i(1, 0), flux * (f.x * (1.0 - f.y)));
    fx_deposit(level, origin + vec2i(0, 1), flux * ((1.0 - f.x) * f.y));
    fx_deposit(level, origin + vec2i(1, 1), flux * (f.x * f.y));
}

fn fx_haze_level(index: u32, radius: f32) -> u32 {
    let dither = hash_unit(pcg(index ^ 0x68e31da4u));
    let top = f32(splat.info.x - 1u);
    return u32(clamp(log2(max(radius, 1.0e-3)) + sprite.splat.y + dither, 1.0, top));
}

@compute @workgroup_size(1)
fn fx_reset_draw() {
    atomicStore(&draw.vertices, 0u);
    draw.instances = 1u;
    draw.first_vertex = 0u;
    draw.first_instance = 0u;
}

@compute @workgroup_size(256)
fn fx_splat(@builtin(global_invocation_id) id: vec3u) {
    let local = id.x;
    if (local >= page.count) {
        return;
    }
    let projection = fx_project(local);
    if (!projection.visible) {
        return;
    }
    let sharp = select(1.0, projection.sharpness, splat.info.x > 1u);
    if (projection.display > sprite.splat.x && sharp >= 1.0) {
        let slot = atomicAdd(&draw.vertices, 3u) / 3u;
        large[slot] = local;
        return;
    }
    let ndc = projection.clip.xy / projection.clip.w;
    if (any(abs(ndc) > vec2f(1.1))) {
        return;
    }
    let uv = vec2f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let flux = projection.radiance * (FX_SPRITE_AREA * projection.radius * projection.radius);
    if (sharp > 0.0) {
        fx_bilinear(0u, uv, flux * sharp);
    }
    if (sharp < 1.0) {
        let level = fx_haze_level(page.base + local, projection.radius);
        let area = vec2f(splat.levels[level].xy) / vec2f(splat.levels[0].xy);
        fx_bilinear(level, uv, flux * ((1.0 - sharp) * area.x * area.y));
    }
}
