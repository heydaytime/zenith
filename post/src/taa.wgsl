struct TaaParams {
    output_size: vec2f,
    render_size: vec2f,
    history_cap: f32,
    moving_cap: f32,
    variance_gamma: f32,
    reset: f32,
}

@group(1) @binding(0) var color: texture_2d<f32>;
@group(1) @binding(1) var depth: texture_depth_2d;
@group(1) @binding(2) var history: texture_2d<f32>;
@group(1) @binding(3) var<uniform> params: TaaParams;

fn to_working(c: vec3f) -> vec3f {
    let t = max(c, vec3f(0.0)) / (1.0 + luminance(max(c, vec3f(0.0))));
    return vec3f(
        0.25 * t.r + 0.5 * t.g + 0.25 * t.b,
        0.5 * t.r - 0.5 * t.b,
        -0.25 * t.r + 0.5 * t.g - 0.25 * t.b,
    );
}

fn from_working(w: vec3f) -> vec3f {
    let base = w.x - w.z;
    let t = max(vec3f(base + w.y, w.x + w.z, base - w.y), vec3f(0.0));
    return t / max(1.0 - luminance(t), 1e-3);
}

fn history_tap(uv: vec2f) -> vec4f {
    return textureSampleLevel(history, linear_clamp, uv, 0.0);
}

fn sample_history(uv: vec2f) -> vec4f {
    let size = params.output_size;
    let position = uv * size;
    let center = floor(position - 0.5) + 0.5;
    let f = position - center;
    let f2 = f * f;
    let f3 = f2 * f;
    let w0 = -0.5 * f3 + f2 - 0.5 * f;
    let w1 = 1.5 * f3 - 2.5 * f2 + 1.0;
    let w3 = 0.5 * f3 - 0.5 * f2;
    let w2 = 1.0 - w0 - w1 - w3;
    let w12 = w1 + w2;
    let tc0 = (center - 1.0) / size;
    let tc3 = (center + 2.0) / size;
    let tc12 = (center + w2 / w12) / size;
    let a = w12.x * w0.y;
    let b = w0.x * w12.y;
    let c = w12.x * w12.y;
    let d = w3.x * w12.y;
    let e = w12.x * w3.y;
    let sum = history_tap(vec2f(tc12.x, tc0.y)) * a
        + history_tap(vec2f(tc0.x, tc12.y)) * b
        + history_tap(tc12) * c
        + history_tap(vec2f(tc3.x, tc12.y)) * d
        + history_tap(vec2f(tc12.x, tc3.y)) * e;
    return max(sum / (a + b + c + d + e), vec4f(0.0));
}

fn clip_to_box(value: vec3f, lo: vec3f, hi: vec3f) -> vec3f {
    let center = (hi + lo) * 0.5;
    let extents = max((hi - lo) * 0.5, vec3f(1e-5));
    let offset = value - center;
    let units = abs(offset / extents);
    let largest = max(units.x, max(units.y, units.z));
    if (largest > 1.0) {
        return center + offset / largest;
    }
    return value;
}

fn camera_motion(coord: vec2i, texel_uv: vec2f, unjittered_uv: vec2f, depth_value: f32) -> vec4f {
    let ndc = vec2f(texel_uv.x * 2.0 - 1.0, 1.0 - texel_uv.y * 2.0);
    let world = frame.inv_view_proj * vec4f(ndc, depth_value, 1.0);
    let previous = frame.prev_view_proj * world;
    if (previous.w <= 1e-6 * abs(world.w)) {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    let prev_ndc = previous.xy / previous.w;
    let prev_uv = vec2f(prev_ndc.x * 0.5 + 0.5, 0.5 - prev_ndc.y * 0.5);
    return vec4f(unjittered_uv - prev_uv, 0.0, 0.0);
}

struct Temporal {
    history: vec4f,
    alpha: f32,
    alpha_lo: f32,
    alpha_hi: f32,
    blend: f32,
    history_uv: vec2f,
    reprojected: bool,
}

struct Neighborhood {
    jitter_px: vec2f,
    current: vec3f,
    box_lo: vec3f,
    box_hi: vec3f,
    peak: f32,
    alpha: f32,
    alpha_lo: f32,
    alpha_hi: f32,
    closest: vec2i,
    closest_depth: f32,
}

struct Tally {
    sum: vec3f,
    alpha_sum: f32,
    m1: vec3f,
    m2: vec3f,
    lo: vec3f,
    hi: vec3f,
    alpha_lo: f32,
    alpha_hi: f32,
    closest: vec2i,
    closest_depth: f32,
    surface: f32,
    interior: bool,
}

fn tally_texel(tally: ptr<function, Tally>, coord: vec2i, weight: f32) {
    let texel = textureLoad(color, coord, 0);
    let c = to_working(texel.rgb);
    (*tally).sum += c * weight;
    (*tally).alpha_sum += texel.a * weight;
    (*tally).m1 += c;
    (*tally).m2 += c * c;
    (*tally).lo = min((*tally).lo, c);
    (*tally).hi = max((*tally).hi, c);
    (*tally).alpha_lo = min((*tally).alpha_lo, texel.a);
    (*tally).alpha_hi = max((*tally).alpha_hi, texel.a);
    (*tally).interior = (*tally).interior && surface_of(coord) == (*tally).surface;
    let z = textureLoad(depth, coord, 0);
    if (z > (*tally).closest_depth) {
        (*tally).closest_depth = z;
        (*tally).closest = coord;
    }
}

fn neighborhood(in: FullscreenOut) -> Neighborhood {
    let render_size = params.render_size;
    let jitter_px = frame.jitter.xy * vec2f(0.5, -0.5) * render_size;
    let p = in.position.xy / params.output_size * render_size + jitter_px;
    let center = vec2i(floor(p));
    let last = vec2i(render_size) - vec2i(1);
    let columns = clamp(vec3i(center.x - 1, center.x, center.x + 1), vec3i(0), vec3i(last.x));
    let rows = clamp(vec3i(center.y - 1, center.y, center.y + 1), vec3i(0), vec3i(last.y));
    let offset = vec2f(center) + 0.5 - p;
    let dx = offset.x + vec3f(-1.0, 0.0, 1.0);
    let dy = offset.y + vec3f(-1.0, 0.0, 1.0);
    let wx = exp(-2.29 * dx * dx);
    let wy = exp(-2.29 * dy * dy);

    var tally: Tally;
    tally.lo = vec3f(1e9);
    tally.hi = vec3f(-1e9);
    tally.alpha_lo = 1.0;
    tally.closest_depth = -1.0;
    tally.surface = surface_of(center);
    tally.interior = tally.surface > 0.0 && all(params.render_size == params.output_size);
    tally_texel(&tally, vec2i(columns.x, rows.x), wx.x * wy.x);
    tally_texel(&tally, vec2i(columns.y, rows.x), wx.y * wy.x);
    tally_texel(&tally, vec2i(columns.z, rows.x), wx.z * wy.x);
    tally_texel(&tally, vec2i(columns.x, rows.y), wx.x * wy.y);
    tally_texel(&tally, vec2i(columns.y, rows.y), wx.y * wy.y);
    tally_texel(&tally, vec2i(columns.z, rows.y), wx.z * wy.y);
    tally_texel(&tally, vec2i(columns.x, rows.z), wx.x * wy.z);
    tally_texel(&tally, vec2i(columns.y, rows.z), wx.y * wy.z);
    tally_texel(&tally, vec2i(columns.z, rows.z), wx.z * wy.z);

    let weight_sum = (wx.x + wx.y + wx.z) * (wy.x + wy.y + wy.z);
    let output_offset = offset * params.output_size / render_size;
    var n: Neighborhood;
    n.jitter_px = jitter_px;
    n.alpha_lo = tally.alpha_lo;
    n.alpha_hi = tally.alpha_hi;
    n.closest = tally.closest;
    n.closest_depth = tally.closest_depth;
    n.current = tally.sum / weight_sum;
    n.alpha = tally.alpha_sum / weight_sum;
    n.peak = exp(-2.29 * dot(output_offset, output_offset));
    if (tally.interior) {
        let own = textureLoad(color, center, 0);
        n.current = to_working(own.rgb);
        n.alpha = own.a;
        n.peak = 1.0;
    }
    let mean = tally.m1 / 9.0;
    let sigma = sqrt(max(tally.m2 / 9.0 - mean * mean, vec3f(0.0)));
    n.box_lo = max(mean - sigma * params.variance_gamma, tally.lo);
    n.box_hi = min(mean + sigma * params.variance_gamma, tally.hi);
    return n;
}

fn temporal(in: FullscreenOut, n: Neighborhood) -> Temporal {
    let out_size = params.output_size;
    let render_size = params.render_size;
    let uv = in.position.xy / out_size;
    let closest = n.closest;
    let closest_depth = n.closest_depth;

    let texel_uv = (vec2f(closest) + 0.5) / render_size;
    let unjittered = texel_uv - n.jitter_px / render_size;
    var motion = object_motion(closest);
    var behind = 0.0;
    if (motion.x == 0.0 && motion.y == 0.0) {
        let camera = camera_motion(closest, texel_uv, unjittered, closest_depth);
        motion = camera.xy;
        behind = camera.w;
    }
    let history_uv = uv - motion;
    let offscreen = any(history_uv < vec2f(0.0)) || any(history_uv > vec2f(1.0)) || behind > 0.5;

    var confidence = 0.0;
    var previous = vec3f(0.0);
    let reprojected = !offscreen && params.reset < 0.5;
    if (reprojected) {
        let sampled = sample_history(history_uv);
        confidence = sampled.a;
        previous = to_working(sampled.rgb);
    }
    let speed = length(motion * out_size);
    let cap = mix(params.history_cap, params.moving_cap, clamp(speed * 0.125, 0.0, 1.0));
    confidence = min(confidence, cap);
    let clipped = clip_to_box(previous, n.box_lo, n.box_hi);
    let alpha = n.peak / (n.peak + confidence);
    var out: Temporal;
    out.history = vec4f(from_working(mix(clipped, n.current, alpha)), min(confidence + n.peak, cap));
    out.alpha = n.alpha;
    out.alpha_lo = n.alpha_lo;
    out.alpha_hi = n.alpha_hi;
    out.blend = alpha;
    out.history_uv = history_uv;
    out.reprojected = reprojected;
    return out;
}

@fragment
fn resolve(in: FullscreenOut) -> @location(0) vec4f {
    return temporal(in, neighborhood(in)).history;
}
