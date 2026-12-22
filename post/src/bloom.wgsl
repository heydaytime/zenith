@group(1) @binding(0) var source: texture_2d<f32>;

fn tap(uv: vec2f, offset: vec2f) -> vec3f {
    return textureSampleLevel(source, linear_clamp, uv + offset, 0.0).rgb;
}

fn karis_weight(c: vec3f) -> f32 {
    return 1.0 / (1.0 + luminance(c));
}

struct Taps {
    a: vec3f, b: vec3f, c: vec3f,
    d: vec3f, e: vec3f, f: vec3f,
    g: vec3f, h: vec3f, i: vec3f,
    j: vec3f, k: vec3f, l: vec3f, m: vec3f,
}

fn gather13(uv: vec2f) -> Taps {
    let t = 1.0 / vec2f(textureDimensions(source, 0));
    var s: Taps;
    s.a = tap(uv, t * vec2f(-2.0, -2.0));
    s.b = tap(uv, t * vec2f(0.0, -2.0));
    s.c = tap(uv, t * vec2f(2.0, -2.0));
    s.d = tap(uv, t * vec2f(-2.0, 0.0));
    s.e = tap(uv, vec2f(0.0));
    s.f = tap(uv, t * vec2f(2.0, 0.0));
    s.g = tap(uv, t * vec2f(-2.0, 2.0));
    s.h = tap(uv, t * vec2f(0.0, 2.0));
    s.i = tap(uv, t * vec2f(2.0, 2.0));
    s.j = tap(uv, t * vec2f(-1.0, -1.0));
    s.k = tap(uv, t * vec2f(1.0, -1.0));
    s.l = tap(uv, t * vec2f(-1.0, 1.0));
    s.m = tap(uv, t * vec2f(1.0, 1.0));
    return s;
}

@fragment
fn downsample(in: FullscreenOut) -> @location(0) vec4f {
    let s = gather13(in.uv);
    var color = s.e * 0.125;
    color += (s.a + s.c + s.g + s.i) * 0.03125;
    color += (s.b + s.d + s.f + s.h) * 0.0625;
    color += (s.j + s.k + s.l + s.m) * 0.125;
    return vec4f(color, 1.0);
}

@fragment
fn downsample_karis(in: FullscreenOut) -> @location(0) vec4f {
    let s = gather13(in.uv);
    let center = (s.j + s.k + s.l + s.m) * 0.25;
    let top_left = (s.a + s.b + s.d + s.e) * 0.25;
    let top_right = (s.b + s.c + s.e + s.f) * 0.25;
    let bottom_left = (s.d + s.e + s.g + s.h) * 0.25;
    let bottom_right = (s.e + s.f + s.h + s.i) * 0.25;
    let w_center = karis_weight(center) * 0.5;
    let w_tl = karis_weight(top_left) * 0.125;
    let w_tr = karis_weight(top_right) * 0.125;
    let w_bl = karis_weight(bottom_left) * 0.125;
    let w_br = karis_weight(bottom_right) * 0.125;
    let color = center * w_center + top_left * w_tl + top_right * w_tr + bottom_left * w_bl + bottom_right * w_br;
    let total = w_center + w_tl + w_tr + w_bl + w_br;
    return vec4f(max(color / total, vec3f(0.0)), 1.0);
}

@fragment
fn upsample(in: FullscreenOut) -> @location(0) vec4f {
    let t = 1.0 / vec2f(textureDimensions(source, 0));
    var color = tap(in.uv, vec2f(0.0)) * 4.0;
    color += (tap(in.uv, t * vec2f(0.0, -1.0)) + tap(in.uv, t * vec2f(-1.0, 0.0))
        + tap(in.uv, t * vec2f(1.0, 0.0)) + tap(in.uv, t * vec2f(0.0, 1.0))) * 2.0;
    color += tap(in.uv, t * vec2f(-1.0, -1.0)) + tap(in.uv, t * vec2f(1.0, -1.0))
        + tap(in.uv, t * vec2f(-1.0, 1.0)) + tap(in.uv, t * vec2f(1.0, 1.0));
    return vec4f(color / 16.0, 1.0);
}
