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

const KERNEL: f32 = 2.29;
const OVERSHOOT: f32 = 0.25;
const STILL_GAMMA: f32 = 1.5;
const CLIPPED: f32 = 0.0005;
const RIDGE_HOLD: f32 = 0.95;
const RIDGE_LEVEL: vec2f = vec2f(0.2, 0.6);
const SAME_MOTION: vec2f = vec2f(0.12, 0.4);
const SAME_SURFACE: vec2f = vec2f(0.3, 0.5);
const STRANGER_SHARE: f32 = 0.2;

const LONGEST_MOTION: f32 = 16.0;
const MOTION_STEPS: f32 = 15.0;
const CONFIDENCE_STEPS: f32 = 28.0;
const SMALLEST_NORMAL: u32 = 1024u;

fn to_working(c: vec3f) -> vec3f {
    let light = luminance(c);
    let share = 1.0 / (1.0 + light);
    let y = light * share;
    return vec3f(y, c.rb * share - y);
}

fn from_working(w: vec3f) -> vec3f {
    let red_blue = w.yz + w.x;
    let green = (w.x - 0.2126 * red_blue.x - 0.0722 * red_blue.y) / 0.7152;
    return max(vec3f(red_blue.x, green, red_blue.y), vec3f(0.0)) / max(1.0 - w.x, 1e-3);
}

struct Memory {
    confidence: f32,
    motion: vec2f,
}

fn remember(memory: Memory, position: vec2f) -> f32 {
    let dither = fract(dot(vec3f(position, frame.time.z % 64.0), vec3f(0.754877666, 0.569840296, 0.618033989)));
    let confidence = u32(min(memory.confidence / params.history_cap, 1.0) * CONFIDENCE_STEPS + dither);
    let reach = sqrt(min(abs(memory.motion) / LONGEST_MOTION, vec2f(1.0)));
    let motion = vec2u(sign(memory.motion) * round(reach * MOTION_STEPS) + MOTION_STEPS + 0.5);
    return unpack2x16float(SMALLEST_NORMAL + ((confidence << 10u) | (motion.x << 5u) | motion.y)).x;
}

fn recall(stored: f32) -> Memory {
    let bits = (pack2x16float(vec2f(stored, 0.0)) & 0xffffu) - SMALLEST_NORMAL;
    let reach = (vec2f(vec2u(bits >> 5u, bits) & vec2u(31u)) - MOTION_STEPS) / MOTION_STEPS;
    return Memory(f32(bits >> 10u) / CONFIDENCE_STEPS * params.history_cap, reach * abs(reach) * LONGEST_MOTION);
}

fn history_tap(uv: vec2f) -> vec3f {
    return textureSampleLevel(history, linear_clamp, uv, 0.0).rgb;
}

fn sample_history(uv: vec2f) -> vec3f {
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
    let top = history_tap(vec2f(tc12.x, tc0.y));
    let left = history_tap(vec2f(tc0.x, tc12.y));
    let middle = history_tap(tc12);
    let right = history_tap(vec2f(tc3.x, tc12.y));
    let bottom = history_tap(vec2f(tc12.x, tc3.y));
    let sharp = (top * a + left * b + middle * c + right * d + bottom * e) / (a + b + c + d + e);
    let darkest = min(middle, min(min(top, bottom), min(left, right)));
    let brightest = max(middle, max(max(top, bottom), max(left, right)));
    return clamp(sharp, darkest * (1.0 - OVERSHOOT), brightest * (1.0 + OVERSHOOT));
}

fn history_light(uv: vec2f) -> f32 {
    let light = luminance(history_tap(uv));
    return light / (1.0 + light);
}

fn ridge_in_history(uv: vec2f, strayed: f32, lo: f32, hi: f32) -> f32 {
    let step = 1.0 / params.render_size;
    let sides = vec4f(
        history_light(uv - vec2f(step.x, 0.0)),
        history_light(uv + vec2f(step.x, 0.0)),
        history_light(uv - vec2f(0.0, step.y)),
        history_light(uv + vec2f(0.0, step.y)),
    );
    let outside = max(max(lo - sides, sides - hi), vec4f(0.0));
    let level = min(max(outside.x, outside.y), max(outside.z, outside.w)) / strayed;
    return clamp((RIDGE_LEVEL.y - level) / (RIDGE_LEVEL.y - RIDGE_LEVEL.x), 0.0, 1.0);
}

fn clip_to_box(value: vec3f, center: vec3f, extents: vec3f) -> vec3f {
    let offset = value - center;
    let units = abs(offset / max(extents, vec3f(1e-5)));
    let largest = max(units.x, max(units.y, units.z));
    return select(value, center + offset / largest, largest > 1.0);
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

struct Nearest {
    coord: vec2i,
    depth: f32,
    surface: f32,
    interior: bool,
}

fn visit_depth(nearest: ptr<function, Nearest>, coord: vec2i) {
    let z = textureLoad(depth, coord, 0);
    (*nearest).interior = (*nearest).interior && surface_of(coord) == (*nearest).surface;
    if (z > (*nearest).depth) {
        (*nearest).depth = z;
        (*nearest).coord = coord;
    }
}

fn nearest_surface(center: vec2i) -> Nearest {
    let last = vec2i(params.render_size) - vec2i(1);
    let columns = clamp(vec3i(center.x - 1, center.x, center.x + 1), vec3i(0), vec3i(last.x));
    let rows = clamp(vec3i(center.y - 1, center.y, center.y + 1), vec3i(0), vec3i(last.y));
    var nearest: Nearest;
    nearest.coord = center;
    nearest.depth = -1.0;
    nearest.surface = surface_of(center);
    nearest.interior = nearest.surface > 0.0 && all(params.render_size == params.output_size);
    visit_depth(&nearest, vec2i(columns.x, rows.x));
    visit_depth(&nearest, vec2i(columns.y, rows.x));
    visit_depth(&nearest, vec2i(columns.z, rows.x));
    visit_depth(&nearest, vec2i(columns.x, rows.y));
    visit_depth(&nearest, vec2i(columns.y, rows.y));
    visit_depth(&nearest, vec2i(columns.z, rows.y));
    visit_depth(&nearest, vec2i(columns.x, rows.z));
    visit_depth(&nearest, vec2i(columns.y, rows.z));
    visit_depth(&nearest, vec2i(columns.z, rows.z));
    return nearest;
}

struct Tally {
    sum: vec4f,
    m1: vec3f,
    m2: vec3f,
    alpha_lo: f32,
    alpha_hi: f32,
}

fn tally_texel(tally: ptr<function, Tally>, texel: vec4f, weight: f32) {
    let c = to_working(texel.rgb);
    (*tally).sum += vec4f(c, texel.a) * weight;
    (*tally).m1 += c;
    (*tally).m2 += c * c;
    (*tally).alpha_lo = min((*tally).alpha_lo, texel.a);
    (*tally).alpha_hi = max((*tally).alpha_hi, texel.a);
}

struct Neighborhood {
    current: vec4f,
    mean: vec3f,
    sigma: vec3f,
    alpha_lo: f32,
    alpha_hi: f32,
}

fn neighborhood(center: vec2i, offset: vec2f, kernel: vec2f) -> Neighborhood {
    let one_away = exp(-kernel);
    let lean = exp(2.0 * kernel * offset);
    let wx = vec3f(one_away.x * lean.x, 1.0, one_away.x / lean.x);
    let wy = vec3f(one_away.y * lean.y, 1.0, one_away.y / lean.y);
    let uv = (vec2f(center) + 0.5) / params.render_size;
    var tally: Tally;
    tally.alpha_lo = 1.0;
    tally_texel(&tally, textureSampleLevel(color, nearest_clamp, uv, 0.0, vec2i(-1, -1)), wx.x * wy.x);
    tally_texel(&tally, textureSampleLevel(color, nearest_clamp, uv, 0.0, vec2i(0, -1)), wx.y * wy.x);
    tally_texel(&tally, textureSampleLevel(color, nearest_clamp, uv, 0.0, vec2i(1, -1)), wx.z * wy.x);
    tally_texel(&tally, textureSampleLevel(color, nearest_clamp, uv, 0.0, vec2i(-1, 0)), wx.x * wy.y);
    tally_texel(&tally, textureSampleLevel(color, nearest_clamp, uv, 0.0, vec2i(0, 0)), wx.y * wy.y);
    tally_texel(&tally, textureSampleLevel(color, nearest_clamp, uv, 0.0, vec2i(1, 0)), wx.z * wy.y);
    tally_texel(&tally, textureSampleLevel(color, nearest_clamp, uv, 0.0, vec2i(-1, 1)), wx.x * wy.z);
    tally_texel(&tally, textureSampleLevel(color, nearest_clamp, uv, 0.0, vec2i(0, 1)), wx.y * wy.z);
    tally_texel(&tally, textureSampleLevel(color, nearest_clamp, uv, 0.0, vec2i(1, 1)), wx.z * wy.z);
    var n: Neighborhood;
    n.current = tally.sum / ((wx.x + wx.y + wx.z) * (wy.x + wy.y + wy.z));
    n.mean = tally.m1 / 9.0;
    n.sigma = sqrt(max(tally.m2 / 9.0 - n.mean * n.mean, vec3f(0.0)));
    n.alpha_lo = tally.alpha_lo;
    n.alpha_hi = tally.alpha_hi;
    return n;
}

fn agreement(difference: f32, speed: f32, tolerance: vec2f) -> f32 {
    return clamp(2.0 - 2.0 * difference / (tolerance.x + tolerance.y * speed), 0.0, 1.0);
}

struct Temporal {
    history: vec4f,
    alpha: f32,
    alpha_lo: f32,
    alpha_hi: f32,
    blend: f32,
    history_uv: vec2f,
    reprojected: bool,
    empty: bool,
}

fn temporal(in: FullscreenOut) -> Temporal {
    let ratio = params.output_size / params.render_size;
    let uv = in.position.xy / params.output_size;
    let jitter_px = frame.jitter.xy * vec2f(0.5, -0.5) * params.render_size;
    let sampled_at = uv * params.render_size + jitter_px;
    let center = vec2i(floor(sampled_at));
    let offset = vec2f(center) + 0.5 - sampled_at;

    let nearest = nearest_surface(center);
    let texel_uv = (vec2f(nearest.coord) + 0.5) / params.render_size;
    var motion = object_motion(nearest.coord);
    var behind = 0.0;
    if (motion.x == 0.0 && motion.y == 0.0) {
        let camera = camera_motion(nearest.coord, texel_uv, texel_uv - jitter_px / params.render_size, nearest.depth);
        motion = camera.xy;
        behind = camera.w;
    }
    let motion_px = motion * params.output_size;
    let speed = length(motion_px);
    let history_uv = uv - motion;
    let offscreen = any(history_uv < vec2f(0.0)) || any(history_uv > vec2f(1.0)) || behind > 0.5;
    let reprojected = !offscreen && params.reset < 0.5;

    let cap = mix(params.history_cap, params.moving_cap, clamp(speed * 0.125, 0.0, 1.0));
    var previous = vec3f(0.0);
    var confidence = 0.0;
    var same_motion = 0.0;
    if (reprojected) {
        previous = to_working(sample_history(history_uv));
        let memory = recall(textureSampleLevel(history, nearest_clamp, history_uv, 0.0).a);
        let apart = length(memory.motion - motion_px);
        same_motion = agreement(apart, speed, SAME_MOTION);
        confidence = min(memory.confidence, cap) * mix(STRANGER_SHARE, 1.0, agreement(apart, speed, SAME_SURFACE));
    }

    let kernel = KERNEL * mix(vec2f(1.0), ratio * ratio, min(confidence, 1.0));
    let n = neighborhood(center, offset, kernel);
    var current = n.current;
    let output_offset = offset * ratio;
    var peak = exp(-KERNEL * dot(output_offset, output_offset));
    if (nearest.interior) {
        let own = textureLoad(color, center, 0);
        current = vec4f(to_working(own.rgb), own.a);
        peak = 1.0;
    }

    let extents = n.sigma * params.variance_gamma * mix(STILL_GAMMA, 1.0, clamp(speed * 4.0, 0.0, 1.0));
    var kept = clip_to_box(previous, n.mean, extents);
    if (same_motion > 0.0 && any(abs(kept - previous) > vec3f(CLIPPED))) {
        let strayed = max(abs(previous.x - n.mean.x) - extents.x, 1e-4);
        let ridge = ridge_in_history(history_uv, strayed, n.mean.x - extents.x, n.mean.x + extents.x);
        kept = mix(kept, previous, RIDGE_HOLD * same_motion * ridge);
    }
    let blend = peak / (peak + confidence);
    let memory = Memory(min(confidence + peak, cap), motion_px);

    var out: Temporal;
    out.history = vec4f(from_working(mix(kept, current.rgb, blend)), remember(memory, in.position.xy));
    out.alpha = current.a;
    out.alpha_lo = n.alpha_lo;
    out.alpha_hi = n.alpha_hi;
    out.blend = blend;
    out.history_uv = history_uv;
    out.reprojected = reprojected;
    out.empty = n.alpha_hi <= 0.0 && n.mean.x <= 0.0;
    return out;
}

@fragment
fn resolve(in: FullscreenOut) -> @location(0) vec4f {
    return temporal(in).history;
}
