struct AirView {
    distance: f32,
    sun_across: f32,
    sun_along: f32,
    cloud_radius: f32,
}

@group(2) @binding(0) var<uniform> air: AirView;

const WARP_UNIFORM: u32 = 0u;
const WARP_DENSE_END: u32 = 1u;
const WARP_DENSE_START: u32 = 2u;
const NEAR_STEPS: u32 = 32u;
const BELOW_STEPS: u32 = 12u;
const SKY_STEPS: u32 = 24u;

struct AirRay {
    miss_distance: f32,
    closest: f32,
    nearest: vec3f,
    direction: vec3f,
}

struct Segment {
    light: vec3f,
    transmittance: vec3f,
}

struct Leg {
    start: f32,
    end: f32,
    steps: u32,
    warp: u32,
}

struct AirTexel {
    @location(0) near: vec4f,
    @location(1) far: vec4f,
    @location(2) transmittance: vec4f,
}

fn warp(s: f32, mode: u32) -> f32 {
    if (mode == WARP_DENSE_END) {
        let rest = 1.0 - s;
        return 1.0 - rest * rest;
    }
    if (mode == WARP_DENSE_START) {
        return s * s;
    }
    return s;
}

fn air_ray(miss_distance: f32, azimuth: f32) -> AirRay {
    let sine = miss_distance / air.distance;
    let cosine = sqrt(1.0 - sine * sine);
    let across = vec2f(azimuth, sqrt(max(1.0 - azimuth * azimuth, 0.0)));
    var ray: AirRay;
    ray.miss_distance = miss_distance;
    ray.closest = air.distance * cosine;
    ray.nearest = vec3f(across * cosine, sine) * miss_distance;
    ray.direction = vec3f(across * sine, -cosine);
    return ray;
}

fn march(ray: AirRay, before: Segment, leg: Leg) -> Segment {
    var segment = before;
    if (leg.end <= leg.start) {
        return segment;
    }
    let sun = vec3f(air.sun_across, 0.0, air.sun_along);
    let cos_theta = dot(ray.direction, sun);
    let phase_rayleigh = rayleigh_phase(cos_theta);
    let phase_mie = mie_phase(cos_theta);
    let span = leg.end - leg.start;
    var previous = leg.start;
    for (var i = 0u; i < leg.steps; i++) {
        let next = leg.start + span * warp(f32(i + 1u) / f32(leg.steps), leg.warp);
        let dt = next - previous;
        let point = ray.nearest + ray.direction * (previous + dt * 0.5);
        let r = length(point);
        let medium = sample_medium(r - bottom_radius());
        let mu_sun = dot(point, sun) / r;
        let source = sunlight(r, mu_sun) * (medium.rayleigh * phase_rayleigh + medium.mie * phase_mie)
            + multiple_scattering(r, mu_sun) * medium.scattering;
        let step_transmittance = exp(-medium.extinction * dt);
        let extinction = max(medium.extinction, vec3f(1e-7));
        segment.light += segment.transmittance * (source - source * step_transmittance) / extinction;
        segment.transmittance *= step_transmittance;
        previous = next;
    }
    return segment;
}

fn leg_of(index: u32, miss_distance: f32, meets_ground: bool) -> Leg {
    let entry = -half_chord(miss_distance, top_radius());
    let cloud = -half_chord(miss_distance, air.cloud_radius);
    if (index == 0u) {
        return Leg(entry, cloud, NEAR_STEPS, WARP_DENSE_END);
    }
    if (meets_ground) {
        return Leg(cloud, -half_chord(miss_distance, bottom_radius()), BELOW_STEPS, WARP_UNIFORM);
    }
    if (index == 1u) {
        return Leg(cloud, 0.0, BELOW_STEPS, WARP_DENSE_END);
    }
    return Leg(0.0, -entry, SKY_STEPS, WARP_DENSE_START);
}

@fragment
fn march_air(in: FullscreenOut) -> AirTexel {
    let bottom = bottom_radius();
    let meets_ground = in.uv.x < 0.5;
    let x = texel_to_unit(fract(in.uv.x * 2.0), AIR_RAYS);
    let azimuth = 1.0 - 2.0 * texel_to_unit(in.uv.y, AIR_AZIMUTHS);
    var miss_distance = bottom + x * x * (top_radius() - bottom);
    if (meets_ground) {
        miss_distance = bottom * sqrt(1.0 - x * x * x * x);
    }
    let ray = air_ray(miss_distance, clamp(azimuth, -1.0, 1.0));
    var near = Segment(vec3f(0.0), vec3f(1.0));
    var segment = near;
    let legs = select(3u, 2u, meets_ground);
    for (var index = 0u; index < legs; index++) {
        segment = march(ray, segment, leg_of(index, miss_distance, meets_ground));
        if (index == 0u) {
            near = segment;
            segment.light = vec3f(0.0);
        }
    }
    var texel: AirTexel;
    texel.near = vec4f(near.light, near.transmittance.r);
    texel.far = vec4f(segment.light, near.transmittance.g);
    texel.transmittance = vec4f(segment.transmittance, near.transmittance.b);
    return texel;
}
