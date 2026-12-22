const TRANSMITTANCE_STEPS: u32 = 64u;
const SCATTERING_DIRECTIONS: u32 = 128u;
const SCATTERING_STEPS: u32 = 24u;
const GOLDEN_ANGLE: f32 = 2.39996322972865;

@fragment
fn build_transmittance(in: FullscreenOut) -> @location(0) vec4f {
    let bottom = bottom_radius();
    let top = top_radius();
    let x_mu = texel_to_unit(in.uv.x, TRANSMITTANCE_SIZE.x);
    let x_r = texel_to_unit(in.uv.y, TRANSMITTANCE_SIZE.y);
    let horizon = sqrt(top * top - bottom * bottom);
    let rho = horizon * x_r;
    let r = sqrt(rho * rho + bottom * bottom);
    let d_min = top - r;
    let d_max = rho + horizon;
    let d = d_min + x_mu * (d_max - d_min);
    var mu = 1.0;
    if (d > 0.0) {
        mu = clamp((horizon * horizon - rho * rho - d * d) / (2.0 * r * d), -1.0, 1.0);
    }
    let path = distance_to_sphere_exit(r, mu, top);
    let dt = path / f32(TRANSMITTANCE_STEPS);
    var depth = vec3f(0.0);
    for (var i = 0u; i < TRANSMITTANCE_STEPS; i++) {
        let t = (f32(i) + 0.5) * dt;
        let height = sqrt(r * r + t * t + 2.0 * r * mu * t) - bottom;
        depth += sample_medium(height).extinction * dt;
    }
    return vec4f(exp(-depth), 1.0);
}

struct SphereIntegrals {
    luminance: vec3f,
    transfer: vec3f,
    irradiance: vec3f,
}

fn fibonacci_direction(index: u32, count: u32) -> vec3f {
    let y = 1.0 - (f32(index) + 0.5) * 2.0 / f32(count);
    let ring = sqrt(max(1.0 - y * y, 0.0));
    let phi = f32(index) * GOLDEN_ANGLE;
    return vec3f(cos(phi) * ring, y, sin(phi) * ring);
}

fn integrate_sphere(uv: vec2f) -> SphereIntegrals {
    let bottom = bottom_radius();
    let top = top_radius();
    let mu_sun = texel_to_unit(uv.x, SCATTERING_SIZE.x) * 2.0 - 1.0;
    let r = bottom + clamp(texel_to_unit(uv.y, SCATTERING_SIZE.y), 0.0, 1.0) * (top - bottom) + 0.01;
    let origin = vec3f(0.0, r, 0.0);
    let sun = vec3f(sqrt(max(1.0 - mu_sun * mu_sun, 0.0)), mu_sun, 0.0);
    let albedo = atmosphere.ground.xyz;
    var out: SphereIntegrals;
    out.luminance = vec3f(0.0);
    out.transfer = vec3f(0.0);
    out.irradiance = vec3f(0.0);
    for (var k = 0u; k < SCATTERING_DIRECTIONS; k++) {
        let direction = fibonacci_direction(k, SCATTERING_DIRECTIONS);
        let mu = direction.y;
        let hits_ground = ray_meets_ground(r, mu);
        var path = distance_to_sphere_exit(r, mu, top);
        if (hits_ground) {
            path = distance_to_sphere_entry(r, mu, bottom);
        }
        let dt = path / f32(SCATTERING_STEPS);
        var throughput = vec3f(1.0);
        var radiance = vec3f(0.0);
        var transfer = vec3f(0.0);
        for (var i = 0u; i < SCATTERING_STEPS; i++) {
            let point = origin + direction * ((f32(i) + 0.5) * dt);
            let radius = length(point);
            let medium = sample_medium(radius - bottom);
            let step_transmittance = exp(-medium.extinction * dt);
            let extinction = max(medium.extinction, vec3f(1e-7));
            let mu_point = dot(point, sun) / radius;
            let lit = sunlight(radius, mu_point) * medium.scattering * INV_FOUR_PI;
            radiance += throughput * (lit - lit * step_transmittance) / extinction;
            transfer += throughput * (medium.scattering - medium.scattering * step_transmittance) / extinction;
            throughput *= step_transmittance;
        }
        if (hits_ground) {
            let ground = origin + direction * path;
            let mu_ground = dot(normalize(ground), sun);
            radiance += throughput * sunlight(bottom, mu_ground) * max(mu_ground, 0.0) * albedo / PI;
        }
        out.luminance += radiance;
        out.transfer += transfer;
        out.irradiance += radiance * max(mu, 0.0);
    }
    let count = f32(SCATTERING_DIRECTIONS);
    out.luminance /= count;
    out.transfer /= count;
    out.irradiance *= 4.0 * PI / count;
    return out;
}

struct Scattering {
    @location(0) multiple: vec4f,
    @location(1) irradiance: vec4f,
}

@fragment
fn build_scattering(in: FullscreenOut) -> Scattering {
    let integrals = integrate_sphere(in.uv);
    let series = 1.0 / max(vec3f(1.0) - integrals.transfer, vec3f(1e-3));
    var out: Scattering;
    out.multiple = vec4f(integrals.luminance * series, 1.0);
    out.irradiance = vec4f(integrals.irradiance * series, 1.0);
    return out;
}
