const NEBULA_SHELL: u32 = 1u;
const NEBULA_KNOT: u32 = 2u;
const NEBULA_CLOUD: u32 = 3u;
const NEBULA_REFERENCE_COUNT: f32 = 1048576.0;
const NEBULA_GOLDEN: u32 = 0x9e3779b9u;

fn nebula_key(index: u32, seed: u32) -> u32 {
    return pcg(index ^ pcg(seed + 0x2545f491u));
}

fn nebula_rand(key: u32, salt: u32) -> f32 {
    return hash_unit(pcg(key + salt * NEBULA_GOLDEN));
}

fn nebula_gauss(key: u32, salt: u32) -> f32 {
    let u = max(nebula_rand(key, salt), 1.0e-7);
    return sqrt(-2.0 * log(u)) * cos(TAU * nebula_rand(key, salt + 1u));
}

fn nebula_gauss3(key: u32, salt: u32) -> vec3f {
    return vec3f(nebula_gauss(key, salt), nebula_gauss(key, salt + 2u), nebula_gauss(key, salt + 4u));
}

fn nebula_direction(key: u32, salt: u32) -> vec3f {
    let z = nebula_rand(key, salt) * 2.0 - 1.0;
    let phi = TAU * nebula_rand(key, salt + 1u);
    let ring = sqrt(max(1.0 - z * z, 0.0));
    return vec3f(ring * cos(phi), z, ring * sin(phi));
}

fn nebula_exponential(key: u32, salt: u32, scale: f32, cut: f32) -> f32 {
    return -scale * log(max(1.0 - nebula_rand(key, salt) * cut, 1.0e-6));
}

fn nebula_rotate_y(p: vec3f, angle: f32) -> vec3f {
    let c = cos(angle);
    let s = sin(angle);
    return vec3f(c * p.x + s * p.z, p.y, -s * p.x + c * p.z);
}

fn nebula_rotate_x(p: vec3f, angle: f32) -> vec3f {
    let c = cos(angle);
    let s = sin(angle);
    return vec3f(p.x, c * p.y - s * p.z, s * p.y + c * p.z);
}

fn nebula_gas_size(count: u32) -> f32 {
    return clamp(sqrt(NEBULA_REFERENCE_COUNT / f32(count)), 1.0, 3.0);
}

fn nebula_share(count: u32, share: f32) -> f32 {
    return share * min(NEBULA_REFERENCE_COUNT / f32(count), 1.0);
}

fn nebula_star_size(key: u32, salt: u32) -> f32 {
    return 0.7 + 0.9 * pow(nebula_rand(key, salt), 10.0);
}

const NEBULA_PATTERN_SPEED: f32 = 0.045;
const NEBULA_ROTATION_SPEED: f32 = 0.42;
const NEBULA_ROTATION_CORE: f32 = 0.55;

fn nebula_arm_angle(radius: f32) -> f32 {
    return log(radius / 0.35) * 2.6;
}

fn nebula_arm_wobble(radius: f32, arm: f32) -> f32 {
    return 0.16 * sin(radius * 2.3 + arm * 2.1) + 0.07 * sin(radius * 6.1 + arm * 4.3 + 1.0);
}

fn nebula_orbit_rate(radius: f32) -> f32 {
    return NEBULA_ROTATION_SPEED * inverseSqrt(radius * radius + NEBULA_ROTATION_CORE * NEBULA_ROTATION_CORE);
}

fn nebula_wave_phase(key: u32, salt: u32, radius: f32, contrast: f32, time: f32) -> f32 {
    let u = 2.0 * nebula_rand(key, salt) + (nebula_orbit_rate(radius) - NEBULA_PATTERN_SPEED) * time / PI;
    return PI * (u - contrast / TAU * sin(TAU * u));
}

fn nebula_orbit(key: u32, radius: f32, contrast: f32, lead: f32, spread: f32, time: f32) -> f32 {
    let wave = nebula_wave_phase(key, 3u, radius, contrast, time);
    let side = 0.5 - 0.5 * cos(wave);
    let wobble = mix(nebula_arm_wobble(radius, 0.0), nebula_arm_wobble(radius, 1.0), side);
    return nebula_arm_angle(radius) + wobble + wave + lead + nebula_gauss(key, 4u) * spread + NEBULA_PATTERN_SPEED * time;
}

fn nebula_arm_point(key: u32, radius: f32, lead: f32, spread: f32, time: f32) -> f32 {
    let arm = floor(nebula_rand(key, 3u) * 2.0);
    return nebula_arm_angle(radius) + nebula_arm_wobble(radius, arm) + arm * PI + lead + nebula_gauss(key, 4u) * spread + NEBULA_PATTERN_SPEED * time;
}

fn nebula_disk(radius: f32, theta: f32, thickness: f32, key: u32) -> vec3f {
    return vec3f(cos(theta) * radius, nebula_gauss(key, 6u) * thickness, sin(theta) * radius);
}

fn nebula_galaxy_gas(key: u32, count: u32, time: f32) -> FxShapePoint {
    let role = nebula_rand(key, 1u);
    let scale = nebula_gas_size(count);
    if (role < 0.14) {
        let knot = pcg(key % 520u + 0x7f4a7c15u);
        let radius = 0.8 + nebula_exponential(knot, 2u, 1.4, 0.97);
        let theta = nebula_arm_point(knot, radius, 0.08, 0.03, time);
        let center = vec3f(cos(theta) * radius, nebula_gauss(knot, 6u) * 0.02, sin(theta) * radius);
        let extent = mix(0.4, 1.6, nebula_rand(knot, 9u));
        let position = center + nebula_gauss3(key, 8u) * vec3f(0.05, 0.015, 0.05) * extent;
        return FxShapePoint(position, 0.12 + 0.05 * nebula_rand(key, 20u), scale * extent * mix(2.5, 5.0, nebula_rand(key, 21u)));
    }
    if (role < 0.62) {
        let radius = 0.35 + nebula_exponential(key, 2u, 1.7, 0.985);
        let theta = nebula_arm_point(key, radius, 0.1, 0.06, time);
        let position = nebula_disk(radius, theta, 0.016, key);
        let lane = fx_simplex(position * 2.2 + vec3f(0.0, 0.0, 3.1)).w;
        let cover = smoothstep(-0.45, 0.35, lane) * smoothstep(0.3, 1.3, radius);
        return FxShapePoint(position, 0.62, -scale * cover * mix(2.5, 4.5, nebula_rand(key, 9u)));
    }
    if (role < 0.88) {
        let radius = 0.5 + nebula_exponential(key, 2u, 1.8, 0.985);
        let theta = nebula_orbit(key, radius, 0.72, 0.04, 0.2, time);
        let position = nebula_disk(radius, theta, 0.035, key);
        return FxShapePoint(position, 0.36 + 0.1 * nebula_rand(key, 8u), scale * mix(3.0, 5.5, nebula_rand(key, 9u)));
    }
    let radius = 0.03 + nebula_exponential(key, 2u, 0.75, 0.98);
    let theta = nebula_orbit(key, radius, 0.3, 0.0, 0.6, time);
    let position = nebula_disk(radius, theta, 0.05 + 0.14 * exp(-radius * 1.5), key);
    let heat = mix(0.92, 0.82, smoothstep(0.3, 3.0, radius));
    return FxShapePoint(position, heat, scale * mix(4.0, 7.0, nebula_rand(key, 9u)));
}

fn nebula_galaxy(index: u32, count: u32, seed: u32, time: f32) -> FxShapePoint {
    let key = nebula_key(index, seed);
    if (nebula_rand(key, 11u) < nebula_share(count, 0.12)) {
        return nebula_galaxy_gas(key, count, time);
    }
    let kind = nebula_rand(key, 0u);
    var position: vec3f;
    var heat: f32;
    var size = nebula_star_size(key, 12u);
    if (kind < 0.12) {
        let radius = 0.1 + nebula_exponential(key, 1u, 0.34, 0.99);
        let spin = nebula_orbit_rate(radius) * time + TAU * nebula_rand(key, 13u);
        let shape = nebula_gauss3(key, 2u) * radius * vec3f(0.62, 0.36, 0.62);
        position = nebula_rotate_y(shape, spin);
        heat = 0.9 + 0.08 * nebula_rand(key, 14u);
        size *= 0.6;
    } else if (kind < 0.42) {
        let radius = 0.06 + nebula_exponential(key, 2u, 1.2, 0.995);
        let theta = nebula_orbit(key, radius, 0.55, 0.0, 0.3, time);
        let thickness = 0.06 * (1.0 + 1.8 * exp(-radius));
        position = nebula_disk(radius, theta, thickness, key);
        heat = 0.8 + 0.08 * nebula_rand(key, 14u) + 0.06 * exp(-radius);
        size *= 0.75;
    } else if (kind < 0.5) {
        let cloud = pcg(key % 3400u + 0x3c6ef372u);
        let radius = 0.5 + nebula_exponential(cloud, 2u, 1.4, 0.95);
        let theta = nebula_arm_point(cloud, radius, -0.02, 0.22, time);
        let extent = mix(0.025, 0.08, nebula_rand(cloud, 9u));
        position = nebula_disk(radius, theta, 0.02, cloud) + nebula_gauss3(key, 5u) * vec3f(extent, extent * 0.3, extent);
        heat = 0.46 + 0.12 * nebula_rand(key, 1u);
        size = 0.85 + 2.4 * pow(nebula_rand(key, 12u), 14.0);
    } else if (kind < 0.975) {
        let radius = 0.4 + nebula_exponential(key, 2u, 0.95, 0.94) + nebula_exponential(key, 15u, 0.95, 0.94);
        let age = nebula_rand(key, 1u);
        let theta = nebula_orbit(key, radius, mix(0.82, 0.6, age), -0.02, mix(0.13, 0.3, age), time);
        position = nebula_disk(radius, theta, 0.02 + 0.035 * age, key);
        heat = mix(0.44, 0.68, age);
        size = mix(0.8, 1.0, age) + 2.4 * pow(nebula_rand(key, 12u), 16.0);
    } else {
        let radius = 0.8 + 4.5 * pow(nebula_rand(key, 1u), 1.6);
        position = nebula_direction(key, 2u) * radius * vec3f(1.0, 0.7, 1.0);
        position = nebula_rotate_y(position, nebula_orbit_rate(radius) * 0.3 * time);
        heat = 0.8 + 0.1 * nebula_rand(key, 4u);
        size = 0.3;
    }
    return FxShapePoint(position, heat, size);
}

fn nebula_shell(index: u32, count: u32, seed: u32, time: f32) -> FxShapePoint {
    let key = nebula_key(index, seed);
    let kind = nebula_rand(key, 0u);
    var position: vec3f;
    var heat: f32;
    var size = nebula_star_size(key, 12u);
    if (nebula_rand(key, 11u) < nebula_share(count, 0.08)) {
        position = nebula_direction(key, 1u) * (3.1 + nebula_gauss(key, 3u) * 0.22);
        heat = 0.3 + 0.1 * nebula_rand(key, 8u);
        size = nebula_gas_size(count) * 6.0;
    } else if (kind < 0.05) {
        position = nebula_gauss3(key, 1u) * 0.22;
        heat = 0.68 + 0.06 * nebula_rand(key, 8u);
    } else if (kind < 0.2) {
        let angle = TAU * nebula_rand(key, 1u);
        let ring = 4.3 + nebula_gauss(key, 3u) * 0.1 + 0.12 * fx_simplex(vec3f(cos(angle), sin(angle), 0.0) * 2.0).w;
        position = vec3f(cos(angle) * ring, nebula_gauss(key, 5u) * 0.06, sin(angle) * ring);
        heat = 0.56 + 0.1 * nebula_rand(key, 8u);
    } else if (kind < 0.32) {
        let along = pow(nebula_rand(key, 1u), 0.7) * 5.6;
        let side = select(-1.0, 1.0, nebula_rand(key, 2u) < 0.5);
        let width = 0.08 + along * 0.07;
        let radial = nebula_gauss3(key, 3u) * width;
        position = vec3f(radial.x, side * along, radial.z);
        heat = mix(0.62, 0.12, along / 5.6);
    } else {
        let direction = nebula_direction(key, 1u);
        let swirl = fx_simplex(direction * 2.2).w;
        let ridge = 1.0 - abs(fx_simplex(direction * 4.5 + vec3f(swirl * 0.6)).w);
        let squash = vec3f(1.0, 1.12, 1.0);
        position = direction * squash * (3.1 + nebula_gauss(key, 3u) * 0.045 + 0.12 * swirl);
        heat = 0.16 + 0.44 * pow(ridge, 5.0);
    }
    let spun = nebula_rotate_y(position, time * 0.12);
    return FxShapePoint(nebula_rotate_x(spun, 0.38), heat, size);
}

fn nebula_knot(index: u32, count: u32, seed: u32, time: f32) -> FxShapePoint {
    let key = nebula_key(index, seed);
    let u = TAU * fract(nebula_rand(key, 1u) + time * 0.015);
    let ring = 2.3 + 1.05 * cos(3.0 * u);
    let center = vec3f(ring * cos(2.0 * u), 1.2 * sin(3.0 * u), ring * sin(2.0 * u));
    let role = nebula_rand(key, 0u);
    let gas = nebula_rand(key, 11u) < nebula_share(count, 0.1);
    let tube = select(select(0.075, 0.03, role < 0.3), 0.2, gas);
    let heat = 0.12 + 0.46 * (0.5 + 0.5 * sin(u * 2.0 + 0.6)) + select(0.0, 0.12, role < 0.3);
    var size = select(nebula_star_size(key, 12u), nebula_gas_size(count) * mix(4.0, 7.0, nebula_rand(key, 9u)), gas);
    let position = center + nebula_gauss3(key, 2u) * tube;
    return FxShapePoint(nebula_rotate_y(position, time * 0.05), heat, size);
}

fn nebula_filament(p: vec3f, frequency: f32, pull: f32) -> vec3f {
    let field = fx_simplex(p * frequency);
    let slope = max(dot(field.xyz, field.xyz), 0.04) * frequency;
    return p - field.xyz * (field.w / slope) * pull;
}

fn nebula_cloud(index: u32, count: u32, seed: u32, time: f32) -> FxShapePoint {
    let key = nebula_key(index, seed);
    let kind = nebula_rand(key, 0u);
    let offset = vec3f(f32(seed & 255u) * 0.37);
    let direction = nebula_direction(key, 1u);
    let warp = fx_simplex(direction * 1.25 + offset).w;
    let radius = 3.7 * pow(nebula_rand(key, 3u), 0.5) * (0.74 + 0.4 * warp);
    var position = direction * radius;
    let wisp = nebula_rand(key, 5u) < 0.62;
    if (wisp) {
        position = nebula_filament(position + offset, 0.62, 0.9) - offset;
        position = nebula_filament(position + offset * 1.7, 1.4, 0.6) - offset * 1.7;
    }
    let shell = smoothstep(0.4, 3.7, length(position));
    var heat = mix(0.58, 0.05, shell) + 0.06 * nebula_gauss(key, 4u);
    var size = nebula_star_size(key, 12u) * select(1.0, 0.8, wisp);
    if (nebula_rand(key, 11u) < nebula_share(count, 0.1)) {
        size = nebula_gas_size(count) * mix(4.0, 7.0, nebula_rand(key, 6u));
        heat = mix(0.5, 0.08, shell);
    } else if (kind < 0.015) {
        heat = 0.7;
        size = 1.5;
    }
    return FxShapePoint(nebula_rotate_y(position, time * 0.03), heat, size);
}

fn fx_shape(shape: u32, index: u32, count: u32, seed: u32, time: f32) -> FxShapePoint {
    switch shape {
        case NEBULA_SHELL: {
            return nebula_shell(index, count, seed, time);
        }
        case NEBULA_KNOT: {
            return nebula_knot(index, count, seed, time);
        }
        case NEBULA_CLOUD: {
            return nebula_cloud(index, count, seed, time);
        }
        default: {
            return nebula_galaxy(index, count, seed, time);
        }
    }
}
