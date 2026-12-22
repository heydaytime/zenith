const NIGHT_FLOOR: vec3f = vec3f(0.018, 0.02, 0.045);
const SODIUM: vec3f = vec3f(1.0, 0.43, 0.11);
const LED: vec3f = vec3f(0.84, 0.9, 1.0);
const LED_SHARE: f32 = 0.28;
const TOWN_CELL_KM: f32 = 2.4;
const STREET_CELL_KM: f32 = 0.7;
const TOWN_SHARE: f32 = 0.5;
const STREET_SHARE: f32 = 0.42;
const LAMP_CORE_KM: f32 = 0.04;
const LAMP_MAX_SIGMA: f32 = 0.32;
const HALO_SHARE: f32 = 0.12;
const HALO_SCALE: f32 = 3.5;
const DENSE_CITY: f32 = 0.16;
const BLOCK_CELLS: f32 = 3.0;

fn night_sample(ground: Shell, scale: f32) -> vec3f {
    let size = vec2f(textureDimensions(night_texture));
    let texel_km = TAU * bottom_radius() / size.x;
    if (scale > 1.0 || ground.footprint * 2.0 > texel_km) {
        return textureSampleGrad(night_texture, earth_sampler, ground.uv, ground.gx * scale, ground.gy * scale).rgb;
    }
    return bspline(night_texture, ground.uv).rgb;
}

fn bspline(source: texture_2d<f32>, uv: vec2f) -> vec4f {
    let size = vec2f(textureDimensions(source));
    let p = uv * size - 0.5;
    let cell = floor(p);
    let f = p - cell;
    let f2 = f * f;
    let f3 = f2 * f;
    let w0 = (1.0 - 3.0 * f + 3.0 * f2 - f3) / 6.0;
    let w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    let w2 = (1.0 + 3.0 * f + 3.0 * f2 - 3.0 * f3) / 6.0;
    let w3 = f3 / 6.0;
    let g0 = w0 + w1;
    let g1 = w2 + w3;
    let low = (cell - 0.5 + w1 / g0) / size;
    let high = (cell + 1.5 + w3 / g1) / size;
    let a = textureSampleLevel(source, earth_sampler, low, 0.0);
    let b = textureSampleLevel(source, earth_sampler, vec2f(high.x, low.y), 0.0);
    let c = textureSampleLevel(source, earth_sampler, vec2f(low.x, high.y), 0.0);
    let d = textureSampleLevel(source, earth_sampler, high, 0.0);
    return g0.y * (g0.x * a + g1.x * b) + g1.y * (g0.x * c + g1.x * d);
}

fn lamp_tint(color: vec3f) -> vec3f {
    return color / luminance(color);
}

fn mean_lamp_tint() -> vec3f {
    return mix(lamp_tint(SODIUM), lamp_tint(LED), LED_SHARE);
}

fn lamp_profile(d2: f32, sigma: f32) -> f32 {
    let s2 = sigma * sigma;
    return exp(-0.5 * d2 / s2) / (TAU * s2);
}

fn lamps(ground: Shell, cell_km: f32, fill: f32, grid: f32, seed: u32) -> vec3f {
    let radius = bottom_radius();
    let y = (0.5 - ground.uv.y) * PI * radius / cell_km;
    let sigma = clamp(ground.footprint * 0.5 / cell_km, LAMP_CORE_KM / cell_km, LAMP_MAX_SIGMA);
    let halo = min(sigma * HALO_SCALE, LAMP_MAX_SIGMA);
    let middle_band = floor(y);
    var total = vec3f(0.0);
    for (var j = -1; j <= 1; j++) {
        let band = middle_band + f32(j);
        let circumference = TAU * radius * max(cos((band + 0.5) * cell_km / radius), 1e-3);
        let count = max(floor(circumference / cell_km), 1.0);
        let stretch = circumference / (count * cell_km);
        let x = ground.uv.x * count;
        let band_seed = pcg(bitcast<u32>(i32(band)) ^ seed);
        let block_seed = pcg(bitcast<u32>(i32(floor(band / BLOCK_CELLS))) ^ seed);
        let middle_column = floor(x);
        for (var i = -1; i <= 1; i++) {
            let column = middle_column + f32(i);
            let wrapped = column - count * floor(column / count);
            let lamp = pcg(u32(wrapped) ^ band_seed);
            if (hash_unit(lamp) > fill) {
                continue;
            }
            var jitter = vec2f(hash_unit(lamp ^ 0x9e3779b9u), hash_unit(lamp ^ 0x85ebca6bu));
            if (hash_unit(pcg(u32(floor(wrapped / BLOCK_CELLS)) ^ block_seed)) < 0.5) {
                jitter.y = mix(jitter.y, 0.5, grid);
            } else {
                jitter.x = mix(jitter.x, 0.5, grid);
            }
            let offset = vec2f((x - column - jitter.x) * stretch, y - band - jitter.y);
            let d2 = dot(offset, offset);
            let shape = mix(lamp_profile(d2, sigma), lamp_profile(d2, halo), HALO_SHARE);
            let tint = select(lamp_tint(SODIUM), lamp_tint(LED), hash_unit(lamp ^ 0xc2b2ae35u) < LED_SHARE);
            let power = -log(max(hash_unit(lamp ^ 0x27d4eb2fu), 1e-4));
            total += tint * (power * shape / stretch);
        }
    }
    return total / fill;
}

fn lamp_resolution(ground: Shell, cell_km: f32) -> f32 {
    return 1.0 - smoothstep(0.3, 0.62, ground.footprint / cell_km);
}

fn city_density(ground: Shell, mu_sun: f32, spread: f32) -> vec2f {
    let darkness = 1.0 - smoothstep(-0.16, -0.02, mu_sun);
    if (darkness <= 0.0) {
        return vec2f(0.0);
    }
    let night = night_sample(ground, 1.0 + spread * 6.0);
    let raw = max(night - NIGHT_FLOOR, vec3f(0.0));
    let density = max(raw.r, max(raw.g, raw.b));
    return vec2f(density, density * smoothstep(0.004, 0.04, density) * darkness * view.lights.x);
}

fn city_glow(cloud: Shell, mu_sun: f32) -> vec3f {
    return mean_lamp_tint() * city_density(cloud, mu_sun, 1.0).y;
}

fn city_lights(ground: Shell, mu_sun: f32, spread: f32) -> vec3f {
    let city = city_density(ground, mu_sun, spread);
    if (city.y <= 0.0) {
        return vec3f(0.0);
    }
    let mean = mean_lamp_tint();
    var shape = mean;
    let streets_resolved = lamp_resolution(ground, STREET_CELL_KM) * (1.0 - spread);
    let towns_resolved = lamp_resolution(ground, TOWN_CELL_KM) * (1.0 - spread);
    if (towns_resolved > 0.0) {
        let fill = clamp(city.x / DENSE_CITY, 0.2, 1.0);
        let street_share = STREET_SHARE * streets_resolved;
        let town_share = (TOWN_SHARE + STREET_SHARE - street_share) * towns_resolved;
        let grid = 1.0 - smoothstep(0.08, 0.22, ground.footprint);
        shape = mean * (1.0 - street_share - town_share);
        for (var scale = 0u; scale < 2u; scale++) {
            let street = scale == 1u;
            let share = select(town_share, street_share, street);
            if (share > 0.0) {
                shape += share * lamps(
                    ground,
                    select(TOWN_CELL_KM, STREET_CELL_KM, street),
                    fill,
                    select(0.0, grid, street),
                    select(0x51ed270bu, 0x2c1b3c6du, street),
                );
            }
        }
    }
    return shape * city.y;
}
