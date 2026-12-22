struct ExposureParams {
    min_log: f32,
    log_range: f32,
    low_percent: f32,
    high_percent: f32,
    min_ev: f32,
    max_ev: f32,
    compensation: f32,
    speed_brighten: f32,
    speed_darken: f32,
    center_weight: f32,
    reset: f32,
    stride: u32,
}

struct ExposureState {
    exposure: f32,
    ev: f32,
    target_ev: f32,
    valid: f32,
}

const BINS: u32 = 128u;

@group(1) @binding(0) var<storage, read_write> histogram: array<atomic<u32>, 128>;
@group(1) @binding(1) var<storage, read_write> state: ExposureState;
@group(1) @binding(2) var<uniform> params: ExposureParams;
@group(1) @binding(3) var source: texture_2d<f32>;

var<workgroup> local_bins: array<atomic<u32>, 128>;
var<workgroup> counts: array<u32, 128>;

fn bin_of(lum: f32) -> u32 {
    if (lum < 1e-7) {
        return 0u;
    }
    let t = clamp((log2(lum) - params.min_log) / params.log_range, 0.0, 1.0);
    return u32(t * f32(BINS - 2u)) + 1u;
}

fn bin_log(bin: u32) -> f32 {
    return params.min_log + (f32(bin) - 0.5) / f32(BINS - 2u) * params.log_range;
}

@compute @workgroup_size(16, 16)
fn build(@builtin(local_invocation_index) local: u32, @builtin(global_invocation_id) id: vec3u) {
    if (local < BINS) {
        atomicStore(&local_bins[local], 0u);
    }
    workgroupBarrier();
    let size = textureDimensions(source, 0);
    let coord = id.xy * params.stride + vec2u(params.stride / 2u);
    if (all(coord < size)) {
        let lum = luminance(textureLoad(source, coord, 0).rgb);
        let uv = (vec2f(coord) + 0.5) / vec2f(size);
        let centered = (uv - vec2f(0.5)) * vec2f(f32(size.x) / f32(size.y), 1.0);
        let focus = 1.0 - smoothstep(0.0, 0.6, length(centered));
        let weight = 1u + u32(round(params.center_weight * 3.0 * focus));
        atomicAdd(&local_bins[bin_of(lum)], weight);
    }
    workgroupBarrier();
    if (local < BINS) {
        let count = atomicLoad(&local_bins[local]);
        if (count > 0u) {
            atomicAdd(&histogram[local], count);
        }
    }
}

fn adapt(current: f32, target_ev: f32, dt: f32) -> f32 {
    let speed = select(params.speed_darken, params.speed_brighten, target_ev > current);
    return current + (target_ev - current) * (1.0 - exp(-dt * speed));
}

@compute @workgroup_size(128)
fn resolve(@builtin(local_invocation_index) local: u32) {
    counts[local] = atomicLoad(&histogram[local]);
    atomicStore(&histogram[local], 0u);
    workgroupBarrier();
    if (local != 0u) {
        return;
    }
    var total = 0.0;
    for (var bin = 1u; bin < BINS; bin++) {
        total += f32(counts[bin]);
    }
    let low = total * params.low_percent;
    let high = total * params.high_percent;
    var cumulative = 0.0;
    var sum = 0.0;
    var weight = 0.0;
    for (var bin = 1u; bin < BINS; bin++) {
        let count = f32(counts[bin]);
        let inside = max(min(cumulative + count, high) - max(cumulative, low), 0.0);
        sum += inside * bin_log(bin);
        weight += inside;
        cumulative += count;
    }
    var target_ev = params.min_ev;
    if (weight > 0.0) {
        target_ev = sum / weight;
    }
    target_ev = clamp(target_ev, params.min_ev, params.max_ev);
    var ev = target_ev;
    if (params.reset < 0.5 && state.valid > 0.5) {
        ev = adapt(state.ev, target_ev, frame.time.y);
    }
    state.ev = ev;
    state.target_ev = target_ev;
    state.valid = 1.0;
    state.exposure = 0.18 * exp2(params.compensation - ev);
}
