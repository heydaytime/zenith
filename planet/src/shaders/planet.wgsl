struct View {
    eye: vec4f,
    right: vec4f,
    up: vec4f,
    forward: vec4f,
    sun: vec4f,
    surface: vec4f,
    lights: vec4f,
    sky: vec4f,
    celestial_x: vec4f,
    celestial_y: vec4f,
    celestial_z: vec4f,
    flags: vec4u,
    stream: vec4f,
    lens: vec4f,
    halo: vec4f,
    air: vec4f,
}

@group(1) @binding(4) var air_near: texture_2d<f32>;
@group(1) @binding(5) var air_far: texture_2d<f32>;
@group(1) @binding(6) var air_transmittance: texture_2d<f32>;
@group(2) @binding(0) var<uniform> view: View;
@group(2) @binding(2) var night_texture: texture_2d<f32>;
@group(2) @binding(3) var cloud_texture: texture_2d<f32>;
@group(2) @binding(4) var surface_texture: texture_2d<f32>;
@group(2) @binding(5) var bathymetry_texture: texture_2d<f32>;
@group(2) @binding(6) var earth_sampler: sampler;

const FLAG_CLOUDS: u32 = 1u;
const FLAG_CLOUD_RELIEF: u32 = 2u;
const FLAG_MILKY_WAY: u32 = 4u;
const FLAG_AIRGLOW: u32 = 8u;
const FLAG_SPACE: u32 = 64u;
const WATER_ALBEDO: vec3f = vec3f(0.0035, 0.0115, 0.032);
const SHELF_ALBEDO: vec3f = vec3f(0.0045, 0.017, 0.036);
const CLOUD_ALBEDO: f32 = 0.82;
const CLOUD_DETAIL_SCALE: f32 = 0.9;
const CLOUD_LACUNARITY: f32 = 2.07;
const OCTAVE_ROTATION: mat3x3f = mat3x3f(0.0, 0.8, 0.6, -0.8, 0.36, -0.48, -0.6, -0.48, 0.64);
const SEA_CELL_KM: f32 = 9.0;
const CLOUD_EROSION: f32 = 0.7;
const CLOUD_EDGE: f32 = 0.2;
const CLOUD_SPREAD: f32 = 3.0;
const AIRGLOW_INNER: f32 = 91.0;
const AIRGLOW_OUTER: f32 = 97.0;
const AIRGLOW_COLOR: vec3f = vec3f(0.45, 1.0, 0.55);
const SUN_PEAK: f32 = 300.0;
const MAX_GRADIENT: f32 = 0.5;
const HALO_BLUE: vec3f = vec3f(0.18, 0.42, 1.0);

struct Ray {
    origin: vec3f,
    direction: vec3f,
    closest: f32,
    miss_distance: f32,
}

struct Air {
    near: vec3f,
    far: vec3f,
    near_transmittance: vec3f,
    transmittance: vec3f,
}

struct Pixel {
    angle: f32,
    ddx: vec3f,
    ddy: vec3f,
}

struct Shell {
    position: vec3f,
    normal: vec3f,
    uv: vec2f,
    gx: vec2f,
    gy: vec2f,
    footprint: f32,
}

fn has_flag(flag: u32) -> bool {
    return (view.flags.x & flag) != 0u;
}

fn make_ray(origin: vec3f, direction: vec3f) -> Ray {
    var ray: Ray;
    ray.origin = origin;
    ray.direction = direction;
    ray.closest = -dot(origin, direction);
    ray.miss_distance = length(origin + direction * ray.closest);
    return ray;
}

fn sphere_span(ray: Ray, radius: f32) -> vec2f {
    if (ray.miss_distance >= radius) {
        return vec2f(-1.0);
    }
    let half = half_chord(ray.miss_distance, radius);
    return vec2f(ray.closest - half, ray.closest + half);
}

fn equirect_uv(normal: vec3f) -> vec2f {
    let longitude = atan2(normal.x, normal.z);
    let latitude = asin(clamp(normal.y, -1.0, 1.0));
    return vec2f(longitude / TAU + 0.5, 0.5 - latitude / PI);
}

fn east_of(normal: vec3f) -> vec3f {
    let horizontal = max(length(normal.xz), 1e-6);
    return vec3f(normal.z, 0.0, -normal.x) / horizontal;
}

fn equirect_gradient(normal: vec3f, offset: vec3f, radius: f32) -> vec2f {
    let east = east_of(normal);
    let north = cross(normal, east);
    let cos_latitude = max(length(normal.xz), 1e-4);
    let du = dot(offset, east) / (TAU * radius * cos_latitude);
    let dv = -dot(offset, north) / (PI * radius);
    return clamp(vec2f(du, dv), vec2f(-MAX_GRADIENT), vec2f(MAX_GRADIENT));
}

fn shell_at(ray: Ray, t: f32, radius: f32, pixel: Pixel) -> Shell {
    var shell: Shell;
    shell.normal = normalize(ray.origin + ray.direction * t);
    shell.position = shell.normal * radius;
    shell.uv = equirect_uv(shell.normal);
    let facing = min(dot(ray.direction, shell.normal), -0.02);
    let dx = t * (pixel.ddx - ray.direction * (dot(pixel.ddx, shell.normal) / facing));
    let dy = t * (pixel.ddy - ray.direction * (dot(pixel.ddy, shell.normal) / facing));
    shell.gx = equirect_gradient(shell.normal, dx, radius);
    shell.gy = equirect_gradient(shell.normal, dy, radius);
    shell.footprint = max(length(dx), length(dy));
    return shell;
}

fn cloud_radius() -> f32 {
    return bottom_radius() + view.forward.w;
}

fn cloud_opacity(coverage: f32) -> f32 {
    return clamp((coverage - 0.04) * view.lights.w, 0.0, 1.0) * view.lights.z;
}

fn cloud_coverage(uv: vec2f, gx: vec2f, gy: vec2f) -> f32 {
    let drifted = uv + vec2f(view.up.w, 0.0);
    return cloud_opacity(textureSampleGrad(cloud_texture, earth_sampler, drifted, gx, gy).r);
}

fn magnified_cloud_coverage(uv: vec2f) -> f32 {
    return cloud_opacity(bspline(cloud_texture, uv + vec2f(view.up.w, 0.0)).r);
}

fn cloud_shadow(ground: Shell) -> f32 {
    if (!has_flag(FLAG_CLOUDS)) {
        return 1.0;
    }
    let sun = view.sun.xyz;
    let mu_sun = dot(ground.normal, sun);
    let reach = view.forward.w / max(mu_sun, 0.05);
    let point = normalize(ground.position + sun * reach);
    let blur = vec2f(view.forward.w / (PI * bottom_radius()));
    let coverage = cloud_coverage(equirect_uv(point), ground.gx + blur, ground.gy + blur);
    return 1.0 - view.sky.z * coverage;
}

fn ggx_distribution(n_dot_h: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

fn smith_visibility(n_dot_v: f32, n_dot_l: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let v = n_dot_l * sqrt(n_dot_v * n_dot_v * (1.0 - a2) + a2);
    let l = n_dot_v * sqrt(n_dot_l * n_dot_l * (1.0 - a2) + a2);
    return 0.5 / max(v + l, 1e-6);
}

fn schlick(cos_theta: f32) -> f32 {
    let f0 = 0.02;
    let m = 1.0 - clamp(cos_theta, 0.0, 1.0);
    let m2 = m * m;
    return f0 + (1.0 - f0) * m2 * m2 * m;
}

fn sea_state(ground: Shell) -> f32 {
    let resolved = 1.0 - smoothstep(0.3 * SEA_CELL_KM, SEA_CELL_KM, ground.footprint);
    if (resolved <= 0.0) {
        return 1.0;
    }
    let p = ground.normal * (bottom_radius() / SEA_CELL_KM);
    let swell = gradient_noise(p) * 0.65 + gradient_noise(p * 2.7 + vec3f(7.1, 3.3, 5.9)) * 0.35;
    return mix(1.0, mix(0.6, 1.5, swell), resolved);
}

fn water_radiance(ground: Shell, to_eye: vec3f, direct: vec3f, ambient: vec3f, depth: f32, day: vec3f) -> vec3f {
    let sun = view.sun.xyz;
    let n = ground.normal;
    let n_dot_v = max(dot(n, to_eye), 1e-3);
    let n_dot_l = max(dot(n, sun), 0.0);
    let half_vector = normalize(to_eye + sun);
    let alpha = view.surface.y * sea_state(ground);
    let specular = ggx_distribution(max(dot(n, half_vector), 0.0), alpha)
        * smith_visibility(n_dot_v, n_dot_l, alpha)
        * schlick(dot(to_eye, half_vector)) * n_dot_l;
    let reflectance = schlick(n_dot_v);
    let shelf = 1.0 - smoothstep(0.0, 0.2, depth);
    let turquoise = smoothstep(0.3, 0.5, day.g / max(day.b, 1e-3)) * smoothstep(0.03, 0.1, day.b);
    let shallow = shelf * turquoise * view.surface.w;
    let body = mix(mix(WATER_ALBEDO, SHELF_ALBEDO, shelf), day * 0.8, shallow);
    let diffuse = body * (1.0 - reflectance) / PI * (direct * n_dot_l + ambient);
    return diffuse + direct * specular + reflectance * ambient / PI;
}

fn refine_coast(mask: f32, day: vec3f, magnified: f32) -> f32 {
    let band = 1.0 - abs(2.0 * mask - 1.0);
    let strength = smoothstep(0.0, 0.35, band) * magnified;
    if (strength <= 0.0) {
        return mask;
    }
    let blueness = day.b / max(max(day.r, day.g), 1e-4);
    return mix(mask, smoothstep(1.3, 1.8, blueness), strength);
}

fn ground_radiance(ray: Ray, ground: Shell, cloud_cover: f32) -> vec3f {
    let sun = view.sun.xyz;
    let bottom = bottom_radius();
    let mu_sun = dot(ground.normal, sun);
    let surface = textureSampleGrad(surface_texture, earth_sampler, ground.uv, ground.gx, ground.gy);
    let mask_texel = TAU * bottom / f32(textureDimensions(surface_texture).x);
    let magnified = 1.0 - smoothstep(0.15 * mask_texel, 0.8 * mask_texel, ground.footprint);
    let day = day_color(ground.uv, ground.gx, ground.gy).color;
    let water = refine_coast(surface.b, day, magnified);
    let tangent_normal = (surface.rg * 2.0 - 1.0) * view.surface.x * (1.0 - 0.6 * magnified);
    let east = east_of(ground.normal);
    let north = cross(ground.normal, east);
    let up = sqrt(max(1.0 - dot(tangent_normal, tangent_normal), 0.04));
    let relief = normalize(east * tangent_normal.x + north * tangent_normal.y + ground.normal * up);
    let intensity = view.eye.w;
    let direct = sunlight(bottom, mu_sun) * cloud_shadow(ground) * intensity;
    let ambient = sky_irradiance(bottom, mu_sun) * intensity;
    var land = vec3f(0.0);
    if (water < 1.0) {
        land = day / PI * (direct * max(dot(relief, sun), 0.0) + ambient * (0.6 + 0.4 * up));
    }
    var ocean = vec3f(0.0);
    if (water > 0.0) {
        let depth = textureSampleGrad(bathymetry_texture, earth_sampler, ground.uv, ground.gx, ground.gy).r;
        ocean = water_radiance(ground, -ray.direction, direct, ambient, depth, day);
    }
    let glow = city_lights(ground, mu_sun, cloud_cover) * (1.0 - 0.65 * cloud_cover);
    return mix(land, ocean, water) + glow + day * view.lights.y;
}

fn cloud_texel_km() -> f32 {
    return TAU * bottom_radius() / f32(textureDimensions(cloud_texture).x);
}

fn cloud_magnified(footprint: f32) -> bool {
    return footprint < 0.45 * cloud_texel_km();
}

fn cloud_cell_km() -> f32 {
    return cloud_texel_km() * CLOUD_DETAIL_SCALE;
}

fn cloud_detail_weight(footprint: f32) -> f32 {
    let cell = cloud_cell_km();
    return 1.0 - smoothstep(0.033 * cell, 0.1 * cell, footprint);
}

fn lattice_gradient(cell: vec3i, offset: vec3f) -> f32 {
    let c = bitcast<vec3u>(cell);
    let h = pcg((c.x * 73856093u) ^ (c.y * 19349663u) ^ (c.z * 83492791u));
    let g = vec3f(f32(h & 1023u), f32((h >> 10u) & 1023u), f32((h >> 20u) & 1023u)) / 511.5 - 1.0;
    return dot(g, offset);
}

fn gradient_noise(p: vec3f) -> f32 {
    let cell = vec3i(floor(p));
    let f = fract(p);
    let w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let x00 = mix(lattice_gradient(cell, f), lattice_gradient(cell + vec3i(1, 0, 0), f - vec3f(1.0, 0.0, 0.0)), w.x);
    let x10 = mix(lattice_gradient(cell + vec3i(0, 1, 0), f - vec3f(0.0, 1.0, 0.0)), lattice_gradient(cell + vec3i(1, 1, 0), f - vec3f(1.0, 1.0, 0.0)), w.x);
    let x01 = mix(lattice_gradient(cell + vec3i(0, 0, 1), f - vec3f(0.0, 0.0, 1.0)), lattice_gradient(cell + vec3i(1, 0, 1), f - vec3f(1.0, 0.0, 1.0)), w.x);
    let x11 = mix(lattice_gradient(cell + vec3i(0, 1, 1), f - vec3f(0.0, 1.0, 1.0)), lattice_gradient(cell + vec3i(1, 1, 1), f - vec3f(1.0)), w.x);
    return 0.5 + 0.5 * mix(mix(x00, x10, w.y), mix(x01, x11, w.y), w.z);
}

fn cloud_noise(normal: vec3f, footprint: f32, octaves: u32) -> f32 {
    let angle = view.up.w * TAU;
    let c = cos(angle);
    let s = sin(angle);
    let drifted = vec3f(normal.x * c + normal.z * s, normal.y, normal.z * c - normal.x * s);
    var cell = cloud_cell_km();
    var p = drifted * (cloud_radius() / cell);
    var sum = 0.0;
    var amplitude = 0.5;
    var total = 0.0;
    for (var octave = 0u; octave < octaves; octave++) {
        let resolved = 1.0 - smoothstep(0.25, 0.5, footprint / cell);
        sum += mix(0.5, gradient_noise(p), resolved) * amplitude;
        p = OCTAVE_ROTATION * p * CLOUD_LACUNARITY + vec3f(1.7, 9.2, 4.1);
        cell /= CLOUD_LACUNARITY;
        total += amplitude;
        amplitude *= 0.5;
    }
    return sum / total;
}

fn erode(coverage: f32, noise: f32, weight: f32, footprint: f32) -> f32 {
    let spread = clamp((noise - 0.5) * CLOUD_SPREAD + 0.5, 0.0, 1.0);
    let threshold = 1.0 - coverage;
    let edge = max(CLOUD_EDGE, 2.0 * CLOUD_SPREAD * footprint / cloud_cell_km());
    let puffs = smoothstep(threshold - edge, threshold + edge, spread);
    return mix(coverage, puffs, weight * CLOUD_EROSION);
}

fn cloud_layer(ray: Ray, cloud: Shell) -> vec4f {
    let sun = view.sun.xyz;
    let detail = cloud_detail_weight(cloud.footprint);
    var smooth_coverage: f32;
    if (cloud_magnified(cloud.footprint)) {
        smooth_coverage = magnified_cloud_coverage(cloud.uv);
    } else {
        smooth_coverage = cloud_coverage(cloud.uv, cloud.gx, cloud.gy);
    }
    var coverage = smooth_coverage;
    var detail_shade = 1.0;
    if (detail > 0.0 && smooth_coverage > 0.0) {
        let noise = cloud_noise(cloud.normal, cloud.footprint, 4u);
        coverage = erode(smooth_coverage, noise, detail, cloud.footprint);
        let toward = normalize(sun - cloud.normal * dot(cloud.normal, sun) + cloud.normal * 1e-4);
        let sunward = cloud_noise(normalize(cloud.position + toward * cloud_texel_km() * 0.16), cloud.footprint, 2u);
        detail_shade = 1.0 + detail * clamp((noise - sunward) * 3.0, -0.5, 0.5);
    }
    let facing = max(-dot(ray.direction, cloud.normal), 0.06);
    let alpha = 1.0 - pow(1.0 - min(coverage, 0.995), 1.0 / facing);
    if (alpha <= 1e-3) {
        return vec4f(0.0);
    }
    let mu_sun = dot(cloud.normal, sun);
    let radius = cloud_radius();
    var shade = 1.0;
    if (has_flag(FLAG_CLOUD_RELIEF)) {
        let toward_sun = sun - cloud.normal * mu_sun;
        let reach = 18.0 + 60.0 * (1.0 - clamp(mu_sun, 0.0, 1.0));
        let nudge = equirect_gradient(cloud.normal, toward_sun * reach, radius);
        let sunward = cloud_coverage(cloud.uv + nudge, cloud.gx, cloud.gy);
        shade = clamp(1.0 + (coverage - sunward) * (1.5 + 3.0 * (1.0 - clamp(mu_sun, 0.0, 1.0))), 0.35, 1.5);
    }
    let wrap = clamp((mu_sun + 0.12) / 1.12, 0.0, 1.0);
    let intensity = view.eye.w;
    let direct = sunlight(radius, mu_sun) * intensity * wrap * shade * detail_shade;
    let ambient = sky_irradiance(radius, mu_sun) * intensity;
    let thickness = 0.55 + 0.45 * coverage;
    let lit = CLOUD_ALBEDO * thickness / PI * (direct + ambient);
    let underglow = city_glow(cloud, mu_sun) * 0.08 * coverage;
    return vec4f(lit + underglow, alpha);
}

fn airglow(ray: Ray, hits_ground: bool) -> vec3f {
    if (!has_flag(FLAG_AIRGLOW)) {
        return vec3f(0.0);
    }
    let inner = sphere_span(ray, bottom_radius() + AIRGLOW_INNER);
    let outer = sphere_span(ray, bottom_radius() + AIRGLOW_OUTER);
    if (outer.y <= 0.0) {
        return vec3f(0.0);
    }
    var path = (outer.y - outer.x) - max(inner.y - inner.x, 0.0);
    if (hits_ground) {
        path *= 0.5;
    }
    let tangent = normalize(ray.origin + ray.direction * ray.closest);
    let night = smoothstep(0.1, -0.2, dot(tangent, view.sun.xyz));
    return AIRGLOW_COLOR * path * view.sky.w * night;
}

fn background(ray: Ray, pixel: Pixel) -> vec3f {
    if (!has_flag(FLAG_SPACE)) {
        return vec3f(0.0);
    }
    let sun = view.sun.xyz;
    let disc = view.eye.w * view.sun.w * sun_disc(ray.direction, sun, pixel.angle, atmosphere.ground.w);
    var light = vec3f(min(disc, SUN_PEAK / max(view.surface.z, 1e-3)));
    let equatorial = vec3f(
        dot(view.celestial_x.xyz, ray.direction),
        dot(view.celestial_y.xyz, ray.direction),
        dot(view.celestial_z.xyz, ray.direction),
    );
    light += star_light(equatorial, pixel.angle) * view.sky.x;
    if (has_flag(FLAG_MILKY_WAY)) {
        light += milky_way(equatorial) * view.sky.y;
    }
    return light;
}

fn air_along(ray: Ray, meets_ground: bool) -> Air {
    let azimuth = dot(ray.direction, view.air.xyz) * view.air.w / max(ray.miss_distance, 1e-3);
    let uv = air_uv(ray.miss_distance, clamp(azimuth, -1.0, 1.0), meets_ground);
    let near = textureSampleLevel(air_near, linear_clamp, uv, 0.0);
    let far = textureSampleLevel(air_far, linear_clamp, uv, 0.0);
    let transmittance = textureSampleLevel(air_transmittance, linear_clamp, uv, 0.0);
    var air: Air;
    air.near = near.rgb * view.eye.w;
    air.far = far.rgb * view.eye.w;
    air.near_transmittance = vec3f(near.a, far.a, transmittance.a);
    air.transmittance = transmittance.rgb;
    return air;
}

fn through_air(air: Air, cloud: vec4f, behind: vec3f) -> vec3f {
    let below = air.far + air.transmittance * behind;
    return air.near + air.near_transmittance * cloud.rgb * cloud.a + (1.0 - cloud.a) * below;
}

fn shade_cloud(ray: Ray, pixel: Pixel) -> vec4f {
    if (!has_flag(FLAG_CLOUDS) || ray.closest <= 0.0 || ray.miss_distance >= cloud_radius()) {
        return vec4f(0.0);
    }
    return cloud_layer(ray, shell_at(ray, sphere_span(ray, cloud_radius()).x, cloud_radius(), pixel));
}

fn shade_sky(ray: Ray, pixel: Pixel, cloud: vec4f) -> vec3f {
    let behind = background(ray, pixel);
    if (ray.closest <= 0.0 || ray.miss_distance >= top_radius()) {
        return behind;
    }
    return airglow(ray, false) + through_air(air_along(ray, false), cloud, behind);
}

fn shade_ground(ray: Ray, pixel: Pixel, cloud: vec4f, ground_distance: f32) -> vec3f {
    let ground = shell_at(ray, ground_distance, bottom_radius(), pixel);
    let surface = ground_radiance(ray, ground, cloud.a);
    return airglow(ray, true) + through_air(air_along(ray, true), cloud, surface);
}

struct PlanetOut {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

fn over_page(light: vec3f) -> vec4f {
    if (has_flag(FLAG_SPACE)) {
        return vec4f(light, 1.0);
    }
    let glow = light * view.halo.x;
    let brightness = luminance(glow);
    let tinted = mix(glow, HALO_BLUE * (brightness / luminance(HALO_BLUE)), view.halo.z);
    let alpha = clamp(view.halo.y * sqrt(brightness * view.surface.z), 0.0, 1.0);
    return vec4f(tinted, alpha);
}

fn planet_out(color: vec4f, distance: f32, direction: vec3f) -> PlanetOut {
    var out: PlanetOut;
    out.color = color;
    out.depth = 0.0;
    if (distance > 0.0) {
        out.depth = clamp(frame.position.w / (distance * max(dot(direction, view.forward.xyz), 1e-4)), 0.0, 1.0);
    }
    return out;
}

@fragment
fn fs_planet(in: FullscreenOut) -> PlanetOut {
    let ndc = vec2f(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0) - frame.jitter.xy;
    let lens = ndc - view.lens.xy;
    let raw = view.forward.xyz + lens.x * view.right.xyz + lens.y * view.up.xyz;
    let scale = length(raw);
    let direction = raw / scale;
    let ray = make_ray(view.eye.xyz, direction);
    var pixel: Pixel;
    pixel.angle = 2.0 * length(view.up.xyz) * frame.viewport.w / scale;
    let pixel_span = 2.0 * texture_footprint();
    let step_x = view.right.xyz * (pixel_span * frame.viewport.z);
    let step_y = -view.up.xyz * (pixel_span * frame.viewport.w);
    pixel.ddx = (step_x - direction * dot(direction, step_x)) / scale;
    pixel.ddy = (step_y - direction * dot(direction, step_y)) / scale;
    let bottom = bottom_radius();
    let footprint = pixel.angle * max(ray.closest, 1.0);
    let coverage = clamp(0.5 - (ray.miss_distance - bottom) / footprint, 0.0, 1.0);
    var flare = vec4f(0.0);
    if (has_flag(FLAG_SPACE)) {
        flare = vec4f(glare(direction, lens, pixel.angle), 0.0);
    }
    let cloud = shade_cloud(ray, pixel);
    let ground_share = select(coverage, 0.0, ray.closest <= 0.0);
    var color = vec4f(0.0);
    var depth_distance = 0.0;
    if (ground_share < 1.0) {
        color = over_page(shade_sky(ray, pixel, cloud));
    }
    if (ground_share > 0.0) {
        let span = sphere_span(ray, bottom);
        let ground_distance = select(ray.closest, span.x, span.y > 0.0);
        let ground = vec4f(shade_ground(ray, pixel, cloud, ground_distance), 1.0);
        color = mix(color, ground, ground_share);
        depth_distance = select(0.0, ground_distance, ground_share >= 0.5);
    }
    return planet_out(color + flare, depth_distance, direction);
}
