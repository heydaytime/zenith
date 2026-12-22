struct FxForce {
    header: vec4u,
    a: vec4f,
    b: vec4f,
    c: vec4f,
}

struct FxSim {
    counts: vec4u,
    timing: vec4f,
    shapes: vec4u,
    path: vec4f,
    rates: vec4f,
    impulse: FxForce,
    forces: array<FxForce, 16>,
}

struct FxBody {
    position: vec3f,
    velocity: vec3f,
}

const FX_CURL: u32 = 1u;
const FX_POINT: u32 = 2u;
const FX_LINE: u32 = 3u;
const FX_VORTEX: u32 = 4u;
const FX_DRAG: u32 = 5u;
const FX_SHAPE: u32 = 6u;
const FX_IMPULSE: u32 = 7u;
const FX_SHOCK: u32 = 8u;

@group(1) @binding(0) var<uniform> sim: FxSim;
@group(2) @binding(0) var<storage, read_write> positions: array<vec4f>;
@group(2) @binding(1) var<storage, read_write> velocities: array<vec4f>;
@group(2) @binding(2) var<uniform> page: FxPage;

const FX_MORPH_REACH: f32 = 5.0;

fn fx_morph_weight(index: u32, source: vec3f) -> f32 {
    let stagger = sim.timing.w;
    let order = mix(hash_unit(pcg(index ^ pcg(sim.counts.y ^ 0x6a09e667u))), clamp(length(source) / FX_MORPH_REACH, 0.0, 1.0), sim.path.z);
    let t = clamp(sim.timing.z * (1.0 + stagger) - order * stagger, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn fx_path(source: vec3f, destination: vec3f, weight: f32, index: u32) -> vec3f {
    let flight = sin(PI * weight);
    let straight = mix(source, destination, weight);
    let angle = sim.path.x * flight * (0.6 + 0.8 * hash_unit(pcg(index + 0x3c6ef372u)));
    let c = cos(angle);
    let s = sin(angle);
    let turned = vec3f(c * straight.x + s * straight.z, straight.y, -s * straight.x + c * straight.z);
    let lift = normalize(turned + vec3f(0.0, 1.0e-3, 0.0)) * (sim.path.y * flight);
    return turned + lift;
}

fn fx_target(index: u32, time: f32) -> FxShapePoint {
    let count = sim.counts.x;
    let seed = sim.counts.y;
    if (sim.timing.z >= 1.0 || sim.shapes.x == sim.shapes.y) {
        return fx_shape(sim.shapes.y, index, count, seed, time);
    }
    let source = fx_shape(sim.shapes.x, index, count, seed, time);
    let weight = fx_morph_weight(index, source.position);
    if (weight <= 0.0) {
        return source;
    }
    let destination = fx_shape(sim.shapes.y, index, count, seed, time);
    return FxShapePoint(
        fx_path(source.position, destination.position, weight, index),
        mix(source.heat, destination.heat, weight),
        mix(source.size, destination.size, weight),
    );
}

fn fx_window(distance2: f32, inverse_range2: f32) -> f32 {
    return exp(-distance2 * inverse_range2);
}

fn fx_pull(offset: vec3f, strength: f32, softening2: f32, inverse_range2: f32) -> vec3f {
    let distance2 = dot(offset, offset);
    let soft = distance2 + softening2;
    return offset * (strength * fx_window(distance2, inverse_range2) * inverseSqrt(soft * soft * soft));
}

fn fx_curl_field(force: FxForce, position: vec3f, time: f32) -> vec3f {
    var p = position * force.a.x + force.b.xyz * time;
    var amplitude = force.a.y;
    var sum = vec3f(0.0);
    for (var octave = 0u; octave < force.header.y; octave++) {
        sum += fx_curl(p) * amplitude;
        p = p * 2.03 + vec3f(17.1, -9.3, 5.7);
        amplitude *= 0.5;
    }
    return sum;
}

fn fx_flow(position: vec3f, time: f32) -> vec3f {
    var flow = vec3f(0.0);
    for (var i = 0u; i < sim.counts.w; i++) {
        let force = sim.forces[i];
        if (force.header.x == FX_CURL) {
            flow += fx_curl_field(force, position, time);
        }
    }
    return flow;
}

fn fx_acceleration(force: FxForce, body: FxBody, goal: vec3f) -> vec3f {
    switch force.header.x {
        case FX_POINT: {
            return fx_pull(force.a.xyz - body.position, force.a.w, force.b.x, force.b.y);
        }
        case FX_LINE: {
            let relative = body.position - force.a.xyz;
            let offset = force.b.xyz * dot(relative, force.b.xyz) - relative;
            return fx_pull(offset, force.a.w, force.b.w, force.c.x);
        }
        case FX_VORTEX: {
            let relative = body.position - force.a.xyz;
            let radial = relative - force.b.xyz * dot(relative, force.b.xyz);
            return cross(force.b.xyz, radial) * (force.a.w / (dot(radial, radial) + force.b.w));
        }
        case FX_DRAG: {
            return -body.velocity * force.a.x;
        }
        case FX_SHAPE: {
            return (goal - body.position) * force.a.x - body.velocity * force.a.y;
        }
        default: {
            return vec3f(0.0);
        }
    }
}

fn fx_shock(force: FxForce, body: FxBody, grain: f32) -> vec4f {
    let relative = body.position - force.a.xyz;
    let distance = length(relative);
    let front = (distance - force.a.w) * force.b.x;
    let profile = exp(-front * front);
    if (profile < 1.0e-3) {
        return vec4f(0.0);
    }
    let outward = relative / max(distance, 1.0e-4);
    let fingers = 0.55 + 0.45 * fx_simplex(outward * 2.7 + force.a.xyz).w;
    let push = profile * grain * fingers;
    return vec4f(outward * (force.b.y * push), force.b.z * push);
}

fn fx_kick(body: FxBody) -> vec4f {
    let force = sim.impulse;
    if (force.header.x != FX_IMPULSE) {
        return vec4f(0.0);
    }
    let relative = body.position - force.a.xyz;
    let distance2 = dot(relative, relative);
    let falloff = fx_window(distance2, force.b.y);
    let outward = relative * inverseSqrt(max(distance2, 1.0e-6));
    let around = cross(vec3f(0.0, 1.0, 0.0), outward);
    let velocity = (outward * force.a.w + around * force.b.z) * falloff;
    return vec4f(velocity, force.b.x * falloff);
}

fn fx_limit_speed(velocity: vec3f) -> vec3f {
    let speed2 = dot(velocity, velocity);
    let limit = sim.rates.x;
    if (speed2 > limit * limit) {
        return velocity * (limit * inverseSqrt(speed2));
    }
    return velocity;
}

@compute @workgroup_size(256)
fn fx_seed(@builtin(global_invocation_id) id: vec3u) {
    let local = id.x;
    if (local >= page.count) {
        return;
    }
    let index = page.base + local;
    let dt = sim.timing.x;
    let goal = fx_target(index, sim.timing.y);
    let next = fx_target(index, sim.timing.y + dt);
    positions[local] = vec4f(goal.position, goal.heat);
    velocities[local] = vec4f((next.position - goal.position) / dt, goal.size);
}

@compute @workgroup_size(256)
fn fx_simulate(@builtin(global_invocation_id) id: vec3u) {
    let local = id.x;
    if (local >= page.count) {
        return;
    }
    let index = page.base + local;
    let state = positions[local];
    let motion = velocities[local];
    var body = FxBody(state.xyz, motion.xyz);
    var heat = state.w;
    var size = motion.w;
    let dt = sim.timing.x;
    let time = sim.timing.y;
    let steps = sim.counts.z;
    let goal = fx_target(index, time + f32(steps) * dt);
    let flow = fx_flow(body.position, time);
    let kick = fx_kick(body);
    let grain = 0.3 + 0.7 * hash_unit(pcg(index ^ 0x51ed270bu));
    body.velocity += kick.xyz;
    heat += kick.w;
    for (var step = 0u; step < steps; step++) {
        var acceleration = flow;
        for (var i = 0u; i < sim.counts.w; i++) {
            let force = sim.forces[i];
            if (force.header.x == FX_SHOCK) {
                let shock = fx_shock(force, body, grain);
                acceleration += shock.xyz;
                heat += shock.w * dt;
            } else {
                acceleration += fx_acceleration(force, body, goal.position);
            }
        }
        body.velocity = fx_limit_speed(body.velocity + acceleration * dt);
        body.position += body.velocity * dt;
        heat = mix(heat, goal.heat, sim.rates.y);
        size = mix(size, goal.size, sim.rates.z);
    }
    positions[local] = vec4f(body.position, heat);
    velocities[local] = vec4f(body.velocity, size);
}
