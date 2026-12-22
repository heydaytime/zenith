struct Atmosphere {
    rayleigh: vec4f,
    mie: vec4f,
    ozone: vec4f,
    shape: vec4f,
    ground: vec4f,
}

@group(1) @binding(0) var<uniform> atmosphere: Atmosphere;
@group(1) @binding(1) var transmittance_lut: texture_2d<f32>;
@group(1) @binding(2) var multiscattering_lut: texture_2d<f32>;
@group(1) @binding(3) var irradiance_lut: texture_2d<f32>;

const TRANSMITTANCE_SIZE: vec2f = vec2f(256.0, 64.0);
const SCATTERING_SIZE: vec2f = vec2f(32.0, 32.0);
const INV_FOUR_PI: f32 = 0.0795774715459477;

struct Medium {
    rayleigh: vec3f,
    mie: vec3f,
    scattering: vec3f,
    extinction: vec3f,
}

fn bottom_radius() -> f32 {
    return atmosphere.shape.x;
}

fn top_radius() -> f32 {
    return atmosphere.shape.y;
}

fn sample_medium(altitude: f32) -> Medium {
    let rayleigh_density = exp(-max(altitude, 0.0) * atmosphere.rayleigh.w);
    let mie_density = exp(-max(altitude, 0.0) * atmosphere.mie.w);
    let ozone_density = max(0.0, 1.0 - abs(altitude - atmosphere.shape.z) / atmosphere.shape.w);
    var medium: Medium;
    medium.rayleigh = atmosphere.rayleigh.xyz * rayleigh_density;
    medium.mie = vec3f(atmosphere.mie.x * mie_density);
    medium.scattering = medium.rayleigh + medium.mie;
    let mie_extinction = (atmosphere.mie.x + atmosphere.mie.y) * mie_density;
    medium.extinction = medium.rayleigh + vec3f(mie_extinction) + atmosphere.ozone.xyz * ozone_density;
    return medium;
}

fn distance_to_sphere_exit(r: f32, mu: f32, radius: f32) -> f32 {
    let discriminant = r * r * (mu * mu - 1.0) + radius * radius;
    return max(0.0, -r * mu + sqrt(max(discriminant, 0.0)));
}

fn distance_to_sphere_entry(r: f32, mu: f32, radius: f32) -> f32 {
    let discriminant = r * r * (mu * mu - 1.0) + radius * radius;
    return max(0.0, -r * mu - sqrt(max(discriminant, 0.0)));
}

fn ray_meets_ground(r: f32, mu: f32) -> bool {
    let bottom = bottom_radius();
    return mu < 0.0 && r * r * (mu * mu - 1.0) + bottom * bottom >= 0.0;
}

fn unit_to_texel(x: f32, size: f32) -> f32 {
    return 0.5 / size + x * (1.0 - 1.0 / size);
}

fn texel_to_unit(u: f32, size: f32) -> f32 {
    return (u - 0.5 / size) / (1.0 - 1.0 / size);
}

fn transmittance_uv(r_in: f32, mu: f32) -> vec2f {
    let bottom = bottom_radius();
    let top = top_radius();
    let r = clamp(r_in, bottom, top);
    let horizon = sqrt(top * top - bottom * bottom);
    let rho = sqrt(max(r * r - bottom * bottom, 0.0));
    let d = distance_to_sphere_exit(r, mu, top);
    let d_min = top - r;
    let d_max = rho + horizon;
    let x_mu = (d - d_min) / max(d_max - d_min, 1e-4);
    let x_r = rho / horizon;
    return vec2f(unit_to_texel(x_mu, TRANSMITTANCE_SIZE.x), unit_to_texel(x_r, TRANSMITTANCE_SIZE.y));
}

fn transmittance_to_top(r: f32, mu: f32) -> vec3f {
    return textureSampleLevel(transmittance_lut, linear_clamp, transmittance_uv(r, mu), 0.0).rgb;
}

fn scattering_uv(r: f32, mu_sun: f32) -> vec2f {
    let height = clamp((r - bottom_radius()) / (top_radius() - bottom_radius()), 0.0, 1.0);
    let x = clamp(mu_sun * 0.5 + 0.5, 0.0, 1.0);
    return vec2f(unit_to_texel(x, SCATTERING_SIZE.x), unit_to_texel(height, SCATTERING_SIZE.y));
}

fn multiple_scattering(r: f32, mu_sun: f32) -> vec3f {
    return textureSampleLevel(multiscattering_lut, linear_clamp, scattering_uv(r, mu_sun), 0.0).rgb;
}

fn sky_irradiance(r: f32, mu_sun: f32) -> vec3f {
    return textureSampleLevel(irradiance_lut, linear_clamp, scattering_uv(r, mu_sun), 0.0).rgb;
}

fn sun_visibility(r: f32, mu_sun: f32) -> f32 {
    let ratio = bottom_radius() / max(r, bottom_radius());
    let horizon = -sqrt(max(1.0 - ratio * ratio, 0.0));
    let softness = atmosphere.ground.w * sqrt(max(1.0 - horizon * horizon, 1e-4)) + 1e-4;
    return smoothstep(horizon - softness, horizon + softness, mu_sun);
}

fn sunlight(r: f32, mu_sun: f32) -> vec3f {
    return transmittance_to_top(r, mu_sun) * sun_visibility(r, mu_sun);
}

fn rayleigh_phase(cos_theta: f32) -> f32 {
    return 3.0 / (16.0 * PI) * (1.0 + cos_theta * cos_theta);
}

fn mie_phase(cos_theta: f32) -> f32 {
    let g = atmosphere.mie.z;
    let g2 = g * g;
    let denominator = pow(max(1.0 + g2 - 2.0 * g * cos_theta, 1e-4), 1.5);
    return 3.0 / (8.0 * PI) * (1.0 - g2) * (1.0 + cos_theta * cos_theta) / ((2.0 + g2) * denominator);
}
