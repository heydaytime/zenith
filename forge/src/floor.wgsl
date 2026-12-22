struct FloorParams {
    size: f32,
    span: f32,
    tiles: f32,
    puddles: f32,
    seed: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

@group(0) @binding(0) var<uniform> params: FloorParams;

struct FloorTargets {
    @location(0) base_color: vec4f,
    @location(1) surface: vec4f,
    @location(2) normal: vec4f,
}

fn lattice(cell: vec2i, period: i32) -> f32 {
    let wrapped = vec2u((cell % period + period) % period);
    return hash_unit(wrapped.x ^ pcg(wrapped.y ^ pcg(params.seed + u32(period))));
}

fn periodic_noise(p: vec2f, period: i32) -> f32 {
    let cell = vec2i(floor(p));
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = lattice(cell, period);
    let b = lattice(cell + vec2i(1, 0), period);
    let c = lattice(cell + vec2i(0, 1), period);
    let d = lattice(cell + vec2i(1, 1), period);
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

fn fbm(uv: vec2f, base: i32, octaves: i32) -> f32 {
    var sum = 0.0;
    var amplitude = 0.5;
    var period = base;
    var total = 0.0;
    for (var octave = 0; octave < octaves; octave++) {
        sum += periodic_noise(uv * f32(period), period) * amplitude;
        total += amplitude;
        amplitude *= 0.5;
        period *= 2;
    }
    return sum / total;
}

struct Slab {
    edge: f32,
    id: f32,
    local: vec2f,
}

fn slab(uv: vec2f) -> Slab {
    let p = uv * params.tiles;
    let row = floor(p.y);
    let shifted = vec2f(p.x + 0.5 * (row - 2.0 * floor(row * 0.5)), p.y);
    let cell = vec2i(floor(shifted));
    let local = fract(shifted);
    let tiles = i32(params.tiles);
    let wrapped = vec2u((cell % tiles + tiles) % tiles);
    var out: Slab;
    out.local = local;
    out.edge = min(min(local.x, 1.0 - local.x), min(local.y, 1.0 - local.y));
    out.id = hash_unit(wrapped.x * 131u + wrapped.y * 7919u + params.seed);
    return out;
}

fn wetness(uv: vec2f) -> vec2f {
    let field = fbm(uv + vec2f(0.37, 0.11), 3, 4);
    let puddle = smoothstep(params.puddles, params.puddles + 0.05, field);
    let damp = smoothstep(params.puddles - 0.16, params.puddles, field);
    return vec2f(puddle, damp);
}

fn height(uv: vec2f) -> f32 {
    let s = slab(uv);
    let groove = smoothstep(0.0, 0.035, s.edge);
    let tilt = (vec2f(hash_unit(u32(s.id * 65535.0)), hash_unit(u32(s.id * 65535.0) + 17u)) - 0.5) * 0.004;
    let grain = fbm(uv, 48, 4) - 0.5;
    let pits = smoothstep(0.62, 0.8, fbm(uv + vec2f(0.5), 96, 2));
    let stone = groove * 0.012 + dot(s.local - 0.5, tilt) + grain * 0.0016 - pits * 0.0012;
    let water = wetness(uv).x;
    return mix(stone, 0.013, water);
}

@fragment
fn fs_floor(in: FullscreenOut) -> FloorTargets {
    let uv = in.uv;
    let s = slab(uv);
    let wet = wetness(uv);
    let groove = 1.0 - smoothstep(0.0, 0.035, s.edge);
    let speckle = fbm(uv, 128, 2);
    let veins = smoothstep(0.55, 0.75, fbm(uv + vec2f(s.id), 12, 5));
    var albedo = mix(vec3f(0.036, 0.038, 0.042), vec3f(0.07, 0.068, 0.066), s.id);
    albedo = albedo * (0.75 + 0.5 * speckle) + vec3f(0.05, 0.048, 0.045) * veins * 0.6;
    albedo = mix(albedo, vec3f(0.018), groove);
    albedo *= mix(1.0, 0.45, max(wet.y, groove * 0.8));
    var roughness = mix(0.42, 0.68, fbm(uv, 24, 3)) + groove * 0.2;
    roughness = mix(roughness, 0.16, wet.y);
    roughness = mix(roughness, 0.035, wet.x);
    let texel = 1.0 / params.size;
    let step = 2.0 * texel * params.span;
    let dx = (height(uv + vec2f(texel, 0.0)) - height(uv - vec2f(texel, 0.0))) / step;
    let dy = (height(uv - vec2f(0.0, texel)) - height(uv + vec2f(0.0, texel))) / step;
    let normal = normalize(vec3f(-dx, -dy, 1.0));
    var out: FloorTargets;
    out.base_color = vec4f(albedo, 1.0);
    out.surface = vec4f(1.0, clamp(roughness, 0.03, 1.0), 0.0, 1.0);
    out.normal = vec4f(normal * 0.5 + 0.5, 1.0);
    return out;
}
