const AO_PI: f32 = 3.14159265;
const AO_BAYER: array<u32, 16> = array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);

@group(1) @binding(0) var depth_source: texture_depth_2d;

fn load_depth(pixel: vec2i) -> f32 {
    let size = vec2i(ao.full_size);
    return textureLoad(depth_source, clamp(pixel, vec2i(0), size - 1), 0);
}

fn position_at(pixel: vec2i) -> vec3f {
    return ao_view_position(vec2f(pixel) + 0.5, load_depth(pixel));
}

fn safe_acos(x: f32) -> f32 {
    return acos(clamp(x, -1.0, 1.0));
}

@fragment
fn gtao(in: FullscreenOut) -> @location(0) vec4f {
    let half_pixel = vec2i(in.position.xy);
    let pixel = half_pixel * 2;
    let depth = load_depth(pixel);
    if (depth <= 0.0) {
        return vec4f(1.0, 65000.0, 0.0, 0.0);
    }
    let center = ao_view_position(vec2f(pixel) + 0.5, depth);
    let distance = -center.z;
    let view_dir = normalize(-center);
    let normal = view_normal(pixel, center);
    let projected_radius = ao.radius * frame.proj[1][1] * 0.5 * ao.full_size.y / distance;
    let screen_radius = min(projected_radius, ao.max_radius_px);
    if (screen_radius < 1.0) {
        return vec4f(1.0, distance, 0.0, 0.0);
    }
    let falloff_range = max(ao.falloff * ao.radius, 1e-4);
    let falloff_mul = -1.0 / falloff_range;
    let falloff_add = ao.radius / falloff_range;
    let index = AO_BAYER[u32(half_pixel.x & 3) + u32(half_pixel.y & 3) * 4u];
    let slice_noise = (f32(index) + 0.5) / 16.0;
    let step_noise = (f32((index * 7u) % 16u) + 0.5) / 16.0;
    let slices = max(u32(ao.slices), 1u);
    let steps = max(u32(ao.steps), 1u);
    var visibility = 0.0;
    for (var slice = 0u; slice < slices; slice++) {
        let phi = (f32(slice) + slice_noise) / f32(slices) * AO_PI;
        let direction = vec3f(cos(phi), sin(phi), 0.0);
        let screen_direction = vec2f(direction.x, -direction.y);
        let ortho = direction - dot(direction, view_dir) * view_dir;
        let axis = normalize(cross(ortho, view_dir));
        let projected_normal = normal - axis * dot(normal, axis);
        let projected_length = length(projected_normal);
        let cos_normal = clamp(dot(projected_normal, view_dir) / max(projected_length, 1e-4), 0.0, 1.0);
        let normal_angle = sign(dot(ortho, projected_normal)) * safe_acos(cos_normal);
        let low0 = cos(normal_angle + AO_PI * 0.5);
        let low1 = cos(normal_angle - AO_PI * 0.5);
        var horizon0 = low0;
        var horizon1 = low1;
        for (var step = 0u; step < steps; step++) {
            let s = (f32(step) + step_noise) / f32(steps);
            let reach = max(s * s * screen_radius, f32(step + 1u));
            let offset = vec2i(round(screen_direction * reach));
            let delta0 = position_at(pixel + offset) - center;
            let delta1 = position_at(pixel - offset) - center;
            let length0 = max(length(delta0), 1e-5);
            let length1 = max(length(delta1), 1e-5);
            let weight0 = clamp(length0 * falloff_mul + falloff_add, 0.0, 1.0);
            let weight1 = clamp(length1 * falloff_mul + falloff_add, 0.0, 1.0);
            horizon0 = max(horizon0, mix(low0, dot(delta0, view_dir) / length0, weight0));
            horizon1 = max(horizon1, mix(low1, dot(delta1, view_dir) / length1, weight1));
        }
        let h0 = normal_angle + clamp(-safe_acos(horizon1) - normal_angle, -AO_PI * 0.5, AO_PI * 0.5);
        let h1 = normal_angle + clamp(safe_acos(horizon0) - normal_angle, -AO_PI * 0.5, AO_PI * 0.5);
        let arc0 = (cos_normal + 2.0 * h0 * sin(normal_angle) - cos(2.0 * h0 - normal_angle)) * 0.25;
        let arc1 = (cos_normal + 2.0 * h1 * sin(normal_angle) - cos(2.0 * h1 - normal_angle)) * 0.25;
        visibility += projected_length * (arc0 + arc1);
    }
    let result = pow(clamp(visibility / f32(slices), 0.0, 1.0), ao.power);
    return vec4f(max(result, 0.03), distance, 0.0, 0.0);
}
