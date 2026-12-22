const STAR_CELLS: f32 = 320.0;
const STAR_PRESENCE: f32 = 0.6;
const FAINTEST_MAGNITUDE: f32 = 10.0;
const MAGNITUDE_SLOPE: f32 = 0.45;
const GALACTIC_NORTH: vec3f = vec3f(-0.86766, -0.19803, 0.45599);
const GALACTIC_CENTER: vec3f = vec3f(-0.05488, -0.87344, -0.48389);
const SUN_LIMB_DARKENING: f32 = 0.6;

struct CubeCell {
    normal: vec3f,
    tangent: vec3f,
    bitangent: vec3f,
    face: u32,
    coords: vec2f,
}

fn cube_cell(direction: vec3f) -> CubeCell {
    let a = abs(direction);
    var cell: CubeCell;
    if (a.x >= a.y && a.x >= a.z) {
        cell.normal = vec3f(sign(direction.x), 0.0, 0.0);
        cell.tangent = vec3f(0.0, 0.0, 1.0);
        cell.bitangent = vec3f(0.0, 1.0, 0.0);
        cell.face = select(1u, 0u, direction.x > 0.0);
    } else if (a.y >= a.z) {
        cell.normal = vec3f(0.0, sign(direction.y), 0.0);
        cell.tangent = vec3f(1.0, 0.0, 0.0);
        cell.bitangent = vec3f(0.0, 0.0, 1.0);
        cell.face = select(3u, 2u, direction.y > 0.0);
    } else {
        cell.normal = vec3f(0.0, 0.0, sign(direction.z));
        cell.tangent = vec3f(1.0, 0.0, 0.0);
        cell.bitangent = vec3f(0.0, 1.0, 0.0);
        cell.face = select(5u, 4u, direction.z > 0.0);
    }
    let along = dot(direction, cell.normal);
    let face_uv = vec2f(dot(direction, cell.tangent), dot(direction, cell.bitangent)) / along;
    cell.coords = (face_uv * 0.5 + 0.5) * STAR_CELLS;
    return cell;
}

fn planck_rgb(kelvin: f32) -> vec3f {
    let wavelengths = vec3f(0.61, 0.55, 0.465);
    let radiance = 1.0 / (pow(wavelengths, vec3f(5.0)) * (exp(14388.0 / (wavelengths * kelvin)) - 1.0));
    return radiance / max(luminance(radiance), 1e-20);
}

fn star_temperature(seed: f32) -> f32 {
    if (seed < 0.55) {
        return mix(3400.0, 5600.0, seed / 0.55);
    }
    if (seed < 0.85) {
        return mix(5600.0, 9000.0, (seed - 0.55) / 0.3);
    }
    return mix(9000.0, 22000.0, (seed - 0.85) / 0.15);
}

fn star_light(direction: vec3f, pixel_angle: f32) -> vec3f {
    let cell = cube_cell(direction);
    let base = floor(cell.coords);
    let sigma = max(pixel_angle * 0.55, 2.0e-5);
    let inv_two_sigma2 = 0.5 / (sigma * sigma);
    let normalization = pixel_angle * pixel_angle * inv_two_sigma2 / PI;
    var total = vec3f(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let index = base + vec2f(f32(i), f32(j));
            if (any(index < vec2f(0.0)) || any(index >= vec2f(STAR_CELLS))) {
                continue;
            }
            let seed = pcg(u32(index.x) + u32(index.y) * 4099u + cell.face * 16785407u);
            if (hash_unit(seed) > STAR_PRESENCE) {
                continue;
            }
            let offset = vec2f(hash_unit(seed ^ 0x9e3779b9u), hash_unit(seed ^ 0x85ebca6bu)) * 0.8 + 0.1;
            let face_uv = (index + offset) / STAR_CELLS * 2.0 - 1.0;
            let star = normalize(cell.normal + face_uv.x * cell.tangent + face_uv.y * cell.bitangent);
            let chord = direction - star;
            let falloff = exp(-dot(chord, chord) * inv_two_sigma2);
            if (falloff < 1e-4) {
                continue;
            }
            let magnitude = max(FAINTEST_MAGNITUDE + log2(max(hash_unit(seed ^ 0xc2b2ae35u), 1e-9)) * 0.30103 / MAGNITUDE_SLOPE, -1.4);
            let flux = exp2(-1.3287712 * magnitude);
            let tint = mix(vec3f(1.0), planck_rgb(star_temperature(hash_unit(seed ^ 0x27d4eb2fu))), 0.65);
            total += tint * flux * falloff;
        }
    }
    return total * normalization;
}

fn value_noise(p: vec3f) -> f32 {
    let cell = floor(p);
    let f = fract(p);
    let w = f * f * (3.0 - 2.0 * f);
    let c = vec3u(bitcast<u32>(i32(cell.x)), bitcast<u32>(i32(cell.y)), bitcast<u32>(i32(cell.z)));
    let n000 = hash_unit(pcg(c.x + pcg(c.y + pcg(c.z))));
    let n100 = hash_unit(pcg(c.x + 1u + pcg(c.y + pcg(c.z))));
    let n010 = hash_unit(pcg(c.x + pcg(c.y + 1u + pcg(c.z))));
    let n110 = hash_unit(pcg(c.x + 1u + pcg(c.y + 1u + pcg(c.z))));
    let n001 = hash_unit(pcg(c.x + pcg(c.y + pcg(c.z + 1u))));
    let n101 = hash_unit(pcg(c.x + 1u + pcg(c.y + pcg(c.z + 1u))));
    let n011 = hash_unit(pcg(c.x + pcg(c.y + 1u + pcg(c.z + 1u))));
    let n111 = hash_unit(pcg(c.x + 1u + pcg(c.y + 1u + pcg(c.z + 1u))));
    let x00 = mix(n000, n100, w.x);
    let x10 = mix(n010, n110, w.x);
    let x01 = mix(n001, n101, w.x);
    let x11 = mix(n011, n111, w.x);
    return mix(mix(x00, x10, w.y), mix(x01, x11, w.y), w.z);
}

fn milky_way(equatorial: vec3f) -> vec3f {
    let latitude = dot(equatorial, GALACTIC_NORTH);
    let toward_center = dot(equatorial, GALACTIC_CENTER);
    let band = exp(-latitude * latitude / 0.03);
    let bulge = exp(-(1.0 - toward_center) * 5.0) * exp(-latitude * latitude / 0.02);
    var clouds = 0.0;
    var amplitude = 0.5;
    var p = equatorial * 7.0;
    for (var octave = 0; octave < 4; octave++) {
        clouds += value_noise(p) * amplitude;
        p = p * 2.13 + vec3f(3.1, 1.7, 5.3);
        amplitude *= 0.5;
    }
    let dust = smoothstep(0.42, 0.7, clouds) * exp(-latitude * latitude / 0.004);
    let glow = (band * (0.45 + 0.8 * clouds) + bulge * 1.6) * (1.0 - 0.8 * dust);
    return glow * mix(vec3f(0.78, 0.84, 1.0), vec3f(1.0, 0.86, 0.68), bulge / (bulge + band + 1e-3));
}

fn sun_disc(direction: vec3f, sun: vec3f, pixel_angle: f32, radius: f32) -> f32 {
    let separation = length(direction - sun);
    if (separation > radius + 2.0 * pixel_angle) {
        return 0.0;
    }
    let edge = clamp(0.5 + (radius - separation) / pixel_angle, 0.0, 1.0);
    let r = min(separation / radius, 1.0);
    let limb = 1.0 - SUN_LIMB_DARKENING * (1.0 - sqrt(max(1.0 - r * r, 0.0)));
    return edge * limb / (PI * radius * radius * (1.0 - SUN_LIMB_DARKENING / 3.0));
}
