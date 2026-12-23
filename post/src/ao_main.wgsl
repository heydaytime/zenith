const AO_PI: f32 = 3.14159265;
const AO_BAYER: array<u32, 16> = array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);

@group(1) @binding(0) var depth_source: texture_depth_2d;
@group(1) @binding(2) var far_source: texture_2d<f32>;

const FAR_REACH: f32 = 16.0;

fn load_depth(pixel: vec2i) -> f32 {
    let size = vec2i(ao.full_size);
    return textureLoad(depth_source, clamp(pixel, vec2i(0), size - 1), 0);
}

fn position_at(pixel: vec2i) -> vec3f {
    return ao_view_position(vec2f(pixel) + 0.5, ao_distance(load_depth(pixel)));
}

fn far_position_at(pixel: vec2i) -> vec3f {
    let inside = clamp(pixel, vec2i(0), vec2i(ao.full_size) - 1);
    let block = min(inside >> vec2u(2u), vec2i(textureDimensions(far_source)) - 1);
    let measured = pixel_of_block(block) + pixel - inside;
    return ao_view_position(vec2f(measured) + 0.5, textureLoad(far_source, block, 0).r);
}

fn occluder_at(pixel: vec2i, reach: f32) -> vec3f {
    if (reach < FAR_REACH) {
        return position_at(pixel);
    }
    return far_position_at(pixel);
}

fn fast_acos(x: f32) -> f32 {
    let y = abs(x);
    let arc = sqrt(1.0 - y) * (1.5707288 + y * (-0.2121144 + y * (0.0742610 - 0.0187293 * y)));
    return select(AO_PI - arc, arc, x >= 0.0);
}

fn horizon_arc(horizon: f32) -> vec2f {
    let side = 1.0 - horizon * horizon;
    return vec2f(side, fast_acos(horizon) - horizon * sqrt(side));
}

@fragment
fn gtao(in: FullscreenOut) -> @location(0) vec4f {
    let half_pixel = vec2i(in.position.xy);
    let pixel = half_pixel * 2;
    let depth = load_depth(pixel);
    if (depth <= 0.0) {
        return vec4f(1.0, 65000.0, 0.0, 0.0);
    }
    let center = ao_view_position(vec2f(pixel) + 0.5, ao_distance(depth));
    let distance = -center.z;
    let projected_radius = ao.radius * frame.proj[1][1] * 0.5 * ao.full_size.y / distance;
    let screen_radius = min(projected_radius, ao.max_radius_px);
    if (screen_radius < 1.0) {
        return vec4f(1.0, distance, 0.0, 0.0);
    }
    let view_dir = normalize(-center);
    let normal = view_normal(pixel, center);
    let facing = max(dot(normal, view_dir), 0.0);
    let falloff_range = max(ao.falloff * ao.radius, 1e-4);
    let falloff_mul = -1.0 / falloff_range;
    let falloff_add = ao.radius / falloff_range;
    let index = AO_BAYER[u32(half_pixel.x & 3) + u32(half_pixel.y & 3) * 4u];
    let slice_noise = (f32(index) + 0.5) / 16.0;
    let step_noise = (f32((index * 7u) % 16u) + 0.5) / 16.0;
    let slices = u32(ao.slices);
    let steps = u32(ao.steps);
    var visibility = 0.0;
    for (var slice = 0u; slice < slices; slice++) {
        let phi = (f32(slice) + slice_noise) / ao.slices * AO_PI;
        let direction = vec3f(cos(phi), sin(phi), 0.0);
        let screen_direction = vec2f(direction.x, -direction.y);
        let tangent = normalize(direction - dot(direction, view_dir) * view_dir);
        let lean = dot(normal, tangent);
        let sin_normal = lean / max(length(vec2f(lean, facing)), 1e-4);
        var horizon0 = -sin_normal;
        var horizon1 = sin_normal;
        for (var step = 0u; step < steps; step++) {
            let s = (f32(step) + step_noise) / ao.steps;
            let reach = max(s * s * screen_radius, f32(step + 1u));
            let offset = vec2i(round(screen_direction * reach));
            let delta0 = occluder_at(pixel + offset, reach) - center;
            let delta1 = occluder_at(pixel - offset, reach) - center;
            let inverse0 = inverseSqrt(max(dot(delta0, delta0), 1e-10));
            let inverse1 = inverseSqrt(max(dot(delta1, delta1), 1e-10));
            let weight0 = clamp(falloff_mul / inverse0 + falloff_add, 0.0, 1.0);
            let weight1 = clamp(falloff_mul / inverse1 + falloff_add, 0.0, 1.0);
            horizon0 = max(horizon0, mix(-sin_normal, dot(delta0, view_dir) * inverse0, weight0));
            horizon1 = max(horizon1, mix(sin_normal, dot(delta1, view_dir) * inverse1, weight1));
        }
        let arc0 = horizon_arc(min(horizon0, 1.0));
        let arc1 = horizon_arc(min(horizon1, 1.0));
        visibility += facing * (arc0.x + arc1.x) + lean * (arc0.y - arc1.y);
    }
    let result = pow(clamp(visibility * 0.5 / ao.slices, 0.0, 1.0), ao.power);
    return vec4f(max(result, 0.03), distance, 0.0, 0.0);
}
