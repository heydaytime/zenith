struct EasuParams {
    source_size: vec2f,
    output_size: vec2f,
}

@group(1) @binding(0) var source: texture_2d<f32>;
@group(1) @binding(8) var<uniform> easu: EasuParams;

fn easu_tap(base: vec2i, offset: vec2i) -> vec3f {
    let size = vec2i(easu.source_size);
    return textureLoad(source, clamp(base + offset, vec2i(0), size - 1), 0).rgb;
}

fn easu_luma(color: vec3f) -> f32 {
    return color.b * 0.5 + (color.r * 0.5 + color.g);
}

fn easu_direction(weight: f32, above: f32, left: f32, center: f32, right: f32, below: f32) -> vec3f {
    let dir_x = right - left;
    let len_x = clamp(abs(dir_x) / max(max(abs(right - center), abs(center - left)), 1e-5), 0.0, 1.0);
    let dir_y = below - above;
    let len_y = clamp(abs(dir_y) / max(max(abs(below - center), abs(center - above)), 1e-5), 0.0, 1.0);
    return vec3f(dir_x, dir_y, len_x * len_x + len_y * len_y) * weight;
}

fn easu_weight(offset: vec2f, dir: vec2f, len2: vec2f, lobe: f32, clip: f32) -> f32 {
    var v = vec2f(offset.x * dir.x + offset.y * dir.y, offset.x * -dir.y + offset.y * dir.x);
    v *= len2;
    let d2 = min(dot(v, v), clip);
    var wb = 0.4 * d2 - 1.0;
    var wa = lobe * d2 - 1.0;
    wb *= wb;
    wa *= wa;
    wb = 1.5625 * wb - 0.5625;
    return wb * wa;
}

@fragment
fn easu_upscale(in: FullscreenOut) -> @location(0) vec4f {
    let position = (floor(in.position.xy) + 0.5) * easu.source_size / easu.output_size - 0.5;
    let base_f = floor(position);
    let f = position - base_f;
    let base = vec2i(base_f);
    let b = easu_tap(base, vec2i(0, -1));
    let c = easu_tap(base, vec2i(1, -1));
    let e = easu_tap(base, vec2i(-1, 0));
    let ff = easu_tap(base, vec2i(0, 0));
    let g = easu_tap(base, vec2i(1, 0));
    let h = easu_tap(base, vec2i(2, 0));
    let i = easu_tap(base, vec2i(-1, 1));
    let j = easu_tap(base, vec2i(0, 1));
    let k = easu_tap(base, vec2i(1, 1));
    let l = easu_tap(base, vec2i(2, 1));
    let n = easu_tap(base, vec2i(0, 2));
    let o = easu_tap(base, vec2i(1, 2));
    let bl = easu_luma(b);
    let cl = easu_luma(c);
    let el = easu_luma(e);
    let fl = easu_luma(ff);
    let gl = easu_luma(g);
    let hl = easu_luma(h);
    let il = easu_luma(i);
    let jl = easu_luma(j);
    let kl = easu_luma(k);
    let ll = easu_luma(l);
    let nl = easu_luma(n);
    let ol = easu_luma(o);
    var accumulated = easu_direction((1.0 - f.x) * (1.0 - f.y), bl, el, fl, gl, jl);
    accumulated += easu_direction(f.x * (1.0 - f.y), cl, fl, gl, hl, kl);
    accumulated += easu_direction((1.0 - f.x) * f.y, fl, il, jl, kl, nl);
    accumulated += easu_direction(f.x * f.y, gl, jl, kl, ll, ol);
    var dir = accumulated.xy;
    let dir_squared = dot(dir, dir);
    if (dir_squared < 1.0 / 32768.0) {
        dir = vec2f(1.0, 0.0);
    } else {
        dir *= inverseSqrt(dir_squared);
    }
    var len = accumulated.z * 0.5;
    len *= len;
    let stretch = dot(dir, dir) / max(abs(dir.x), abs(dir.y));
    let len2 = vec2f(1.0 + (stretch - 1.0) * len, 1.0 - 0.5 * len);
    let lobe = 0.5 + (0.21 - 0.5) * len;
    let clip = 1.0 / lobe;
    var color = vec3f(0.0);
    var total = 0.0;
    let taps = array<vec3f, 12>(b, c, e, ff, g, h, i, j, k, l, n, o);
    let offsets = array<vec2f, 12>(
        vec2f(0.0, -1.0), vec2f(1.0, -1.0), vec2f(-1.0, 0.0), vec2f(0.0, 0.0),
        vec2f(1.0, 0.0), vec2f(2.0, 0.0), vec2f(-1.0, 1.0), vec2f(0.0, 1.0),
        vec2f(1.0, 1.0), vec2f(2.0, 1.0), vec2f(0.0, 2.0), vec2f(1.0, 2.0),
    );
    for (var tap = 0; tap < 12; tap++) {
        let weight = easu_weight(offsets[tap] - f, dir, len2, lobe, clip);
        color += taps[tap] * weight;
        total += weight;
    }
    let low = min(min(ff, g), min(j, k));
    let high = max(max(ff, g), max(j, k));
    return vec4f(clamp(color / total, low, high), 1.0);
}
