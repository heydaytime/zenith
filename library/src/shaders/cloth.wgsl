struct ClothOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) kind: u32,
}

@vertex
fn vs_cloth(@builtin(vertex_index) index: u32, @builtin(instance_index) kind: u32) -> ClothOut {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    var out: ClothOut;
    out.position = vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
    out.uv = uv;
    out.kind = kind;
    return out;
}

const LINEN: u32 = 0u;
const BUCKRAM: u32 = 1u;
const CANVAS: u32 = 2u;
const LEATHER: u32 = 3u;
const PAPER: u32 = 4u;
const THREADS: f32 = 36.0;

fn seeded(cell: vec2f, period: f32, seed: f32) -> f32 {
    let wrapped = cell - floor(cell / period) * period;
    return hash_unit(u32(wrapped.x) + 4096u * u32(wrapped.y) + 16777u * u32(seed));
}

fn waves(point: vec2f, period: f32, seed: f32) -> f32 {
    let p = point * period;
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = seeded(i, period, seed);
    let b = seeded(i + vec2f(1.0, 0.0), period, seed);
    let c = seeded(i + vec2f(0.0, 1.0), period, seed);
    let d = seeded(i + vec2f(1.0, 1.0), period, seed);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn felt(point: vec2f, period: f32, seed: f32) -> f32 {
    return 0.5 * waves(point, period, seed)
        + 0.3 * waves(point, period * 2.0, seed + 1.0)
        + 0.2 * waves(point, period * 4.0, seed + 2.0);
}

fn stretched(point: vec2f, along: f32, across: f32, seed: f32) -> f32 {
    let p = point * vec2f(across, along);
    let i = floor(p);
    let f = fract(p);
    let u = f.y * f.y * (3.0 - 2.0 * f.y);
    let row = vec2f(i.x, i.y);
    let a = hash_unit(u32(row.x) + 4096u * u32(row.y) + 16777u * u32(seed));
    let b = hash_unit(u32(row.x) + 4096u * u32((row.y + 1.0) % along) + 16777u * u32(seed));
    return mix(a, b, u);
}

struct Weave {
    height: f32,
    tint: f32,
}

fn weave(uv: vec2f, slub: f32) -> Weave {
    let wander = vec2f(waves(uv, 9.0, 3.0), waves(uv, 9.0, 5.0)) - 0.5;
    let point = uv + wander * 0.012 * slub;
    let p = fract(point) * THREADS;
    let cell = floor(p);
    let f = 2.0 * fract(p) - 1.0;
    let warp_body = stretched(fract(point), 5.0, THREADS, 7.0);
    let weft_body = stretched(fract(point.yx), 5.0, THREADS, 11.0);
    let sign = select(-1.0, 1.0, (u32(cell.x) + u32(cell.y)) % 2u == 0u);
    let arch = cos(f * PI * 0.5);
    let round_x = 1.0 - pow(abs(f.x), 2.2) * (1.35 - 0.5 * slub * (warp_body - 0.5));
    let round_y = 1.0 - pow(abs(f.y), 2.2) * (1.35 - 0.5 * slub * (weft_body - 0.5));
    let warp = max(round_x, 0.0) * (0.52 + 0.46 * sign * arch.y) * (0.82 + 0.36 * slub * warp_body);
    let weft = max(round_y, 0.0) * (0.52 - 0.46 * sign * arch.x) * (0.82 + 0.36 * slub * weft_body);
    var out: Weave;
    out.height = max(warp, weft);
    let body = select(weft_body, warp_body, warp > weft);
    out.tint = 0.5 + 0.55 * (body - 0.5) * slub;
    return out;
}

fn pebbles(uv: vec2f, period: f32) -> f32 {
    let p = uv * period;
    let i = floor(p);
    let f = fract(p);
    var first = 8.0;
    var second = 8.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let cell = vec2f(f32(x), f32(y));
            let at = cell + vec2f(seeded(i + cell, period, 21.0), seeded(i + cell, period, 22.0)) - f;
            let d = dot(at, at);
            if (d < first) {
                second = first;
                first = d;
            } else if (d < second) {
                second = d;
            }
        }
    }
    return smoothstep(0.0, 0.42, sqrt(second) - sqrt(first));
}

fn surface(uv: vec2f, kind: u32) -> Weave {
    var out: Weave;
    out.tint = 0.5;
    switch kind {
        case LINEN: {
            out = weave(uv, 1.0);
        }
        case BUCKRAM: {
            out = weave(uv, 0.45);
            out.height = 0.3 + 0.62 * out.height + 0.12 * felt(uv, 40.0, 31.0);
        }
        case CANVAS: {
            out = weave(uv, 1.35);
        }
        case LEATHER: {
            let grain = pebbles(uv, 34.0) * 0.72 + pebbles(uv + 0.37, 71.0) * 0.28;
            out.height = grain + 0.25 * felt(uv, 12.0, 41.0);
            out.tint = 0.34 + 0.3 * grain;
        }
        case PAPER: {
            let fibre = felt(uv, 48.0, 51.0);
            out.height = fibre;
            out.tint = 0.5 + 0.5 * (felt(uv, 90.0, 55.0) - 0.5);
        }
        default: {
            out.height = felt(uv, 14.0, 61.0);
        }
    }
    return out;
}

@fragment
fn fs_cloth(in: ClothOut) -> @location(0) vec4f {
    let step = 1.0 / 512.0;
    let here = surface(in.uv, in.kind);
    let right = surface(in.uv + vec2f(step, 0.0), in.kind).height;
    let under = surface(in.uv + vec2f(0.0, step), in.kind).height;
    let slope = vec2f(right - here.height, under - here.height) * 1.6;
    return vec4f(clamp(slope * 0.5 + 0.5, vec2f(0.0), vec2f(1.0)), clamp(here.height, 0.0, 1.0), clamp(here.tint, 0.0, 1.0));
}
