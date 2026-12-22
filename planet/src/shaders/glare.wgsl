const GLARE_CORE_RADIUS: f32 = 0.006;
const GLARE_CORE_SHARE: f32 = 0.008;
const GLARE_VEIL_RADIUS: f32 = 0.07;
const GLARE_VEIL_SHARE: f32 = 0.0025;
const GLARE_SPIKES: u32 = 3u;
const GLARE_SPIKE_ANGLE: f32 = 0.35;
const GLARE_SPIKE_SHARE: f32 = 0.000012;
const GLARE_SPIKE_REACH: f32 = 0.028;
const GHOST_SHARE: f32 = 0.000008;

struct Ghost {
    position: f32,
    radius: f32,
    tint: vec3f,
}

fn visible_sun() -> vec3f {
    let sun = view.sun.xyz;
    let eye = view.eye.xyz;
    let r = length(eye);
    let mu = dot(eye, sun) / r;
    if (r <= top_radius()) {
        return sunlight(r, mu);
    }
    let ray = make_ray(eye, sun);
    if (ray.closest <= 0.0 || ray.miss_distance >= top_radius()) {
        return vec3f(1.0);
    }
    let above_limb = (ray.miss_distance - bottom_radius()) / ray.closest;
    let fraction = clamp(0.5 + 0.5 * above_limb / atmosphere.ground.w, 0.0, 1.0);
    let t = transmittance_to_top(max(ray.miss_distance, bottom_radius()), 0.0);
    return t * t * fraction;
}

fn glare_lobe(theta2: f32, radius: f32) -> f32 {
    let x = 1.0 + theta2 / (radius * radius);
    return 1.0 / (PI * radius * radius * x * x);
}

fn ghost_disc(ndc: vec2f, center: vec2f, radius: f32, aspect: f32) -> f32 {
    let offset = (ndc - center) * vec2f(aspect, 1.0);
    let distance = length(offset);
    return 1.0 - smoothstep(radius * 0.7, radius, distance);
}

fn glare(direction: vec3f, ndc: vec2f, pixel_angle: f32) -> vec3f {
    let sun = view.sun.xyz;
    let toward = dot(direction, sun);
    let source = visible_sun();
    let strength = view.eye.w * view.sun.w;
    if (max(source.r, max(source.g, source.b)) <= 0.0 || strength <= 0.0) {
        return vec3f(0.0);
    }
    let chord = direction - sun;
    let theta2 = dot(chord, chord);
    var light = GLARE_CORE_SHARE * glare_lobe(theta2, GLARE_CORE_RADIUS) + GLARE_VEIL_SHARE * glare_lobe(theta2, GLARE_VEIL_RADIUS);
    if (toward > 0.0) {
        let right = normalize(view.right.xyz);
        let up = normalize(view.up.xyz);
        let plane = vec2f(dot(chord, right), dot(chord, up));
        let theta = sqrt(theta2);
        let width = max(pixel_angle * 0.6, atmosphere.ground.w * 0.25);
        var spikes = 0.0;
        for (var k = 0u; k < GLARE_SPIKES; k++) {
            let angle = GLARE_SPIKE_ANGLE + f32(k) * PI / f32(GLARE_SPIKES);
            let axis = vec2f(cos(angle), sin(angle));
            let across = abs(plane.x * axis.y - plane.y * axis.x);
            spikes += exp(-across * across / (width * width));
        }
        let falloff = exp(-theta / GLARE_SPIKE_REACH) / (theta + atmosphere.ground.w * 2.0);
        light += GLARE_SPIKE_SHARE * spikes * falloff / (width * TAU * GLARE_SPIKE_REACH);
        let along = dot(sun, view.forward.xyz);
        if (along > 0.0) {
            let sun_ndc = vec2f(
                dot(sun, view.right.xyz) / dot(view.right.xyz, view.right.xyz),
                dot(sun, view.up.xyz) / dot(view.up.xyz, view.up.xyz),
            ) / along;
            let aspect = length(view.right.xyz) / length(view.up.xyz);
            var ghosts = array<Ghost, 3>(
                Ghost(-0.45, 0.09, vec3f(0.45, 0.75, 1.0)),
                Ghost(-0.8, 0.2, vec3f(1.0, 0.8, 0.5)),
                Ghost(-1.35, 0.07, vec3f(0.6, 1.0, 0.7)),
            );
            var ghost_light = vec3f(0.0);
            for (var g = 0u; g < 3u; g++) {
                let ghost = ghosts[g];
                let disc = ghost_disc(ndc, sun_ndc * ghost.position, ghost.radius, aspect);
                ghost_light += ghost.tint * disc / (ghost.radius * ghost.radius);
            }
            let centered = 1.0 - smoothstep(0.6, 1.6, length(sun_ndc));
            return source * strength * (vec3f(light) + GHOST_SHARE * centered * ghost_light);
        }
    }
    return source * strength * light;
}
