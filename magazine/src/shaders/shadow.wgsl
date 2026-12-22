const GOLDEN_ANGLE: f32 = 2.39996323;

struct KeyLight {
    direction: vec3f,
    irradiance: vec3f,
}

struct ShadowPoint {
    uv: vec2f,
    depth: f32,
    inside: bool,
}

fn vogel(index: u32, count: u32, phase: f32) -> vec2f {
    let radius = sqrt((f32(index) + 0.5) / f32(count));
    let theta = f32(index) * GOLDEN_ANGLE + phase;
    return radius * vec2f(cos(theta), sin(theta));
}

fn key_light(world: vec3f) -> KeyLight {
    let offset = scene.key_position.xyz - world;
    let distance_squared = max(dot(offset, offset), 1e-4);
    var light: KeyLight;
    light.direction = offset * inverseSqrt(distance_squared);
    let cosine = dot(-light.direction, scene.key_axis.xyz);
    let cone = smoothstep(scene.key_axis.w, scene.key_color.w, cosine);
    let pool = mix(scene.key_position.w, 1.0, cone * cone);
    light.irradiance = scene.key_color.rgb * pool / distance_squared;
    return light;
}

fn key_lit(light: KeyLight) -> bool {
    return max(light.irradiance.r, max(light.irradiance.g, light.irradiance.b)) > 1e-5;
}

fn shadow_point(world: vec3f, toward_light: vec3f) -> ShadowPoint {
    let biased = world + toward_light * scene.shadow.w * 2.0;
    let projected = scene.shadow_view_proj * vec4f(biased, 1.0);
    var point: ShadowPoint;
    point.uv = projected.xy * vec2f(0.5, -0.5) + 0.5;
    point.depth = projected.z;
    point.inside = all(point.uv >= vec2f(0.0)) && all(point.uv <= vec2f(1.0)) && point.depth < 1.0 && point.depth > 0.0;
    return point;
}

fn hard_shadow(world: vec3f, toward_light: vec3f) -> f32 {
    let point = shadow_point(world, toward_light);
    if (!point.inside) {
        return 1.0;
    }
    return textureSampleCompareLevel(shadow_map, shadow_compare, point.uv, point.depth);
}

fn soft_shadow(world: vec3f, toward_light: vec3f, noise: f32, search_taps: u32, filter_taps: u32) -> f32 {
    let point = shadow_point(world, toward_light);
    if (!point.inside) {
        return 1.0;
    }
    let uv = point.uv;
    let depth = point.depth;
    let size = vec2f(textureDimensions(shadow_map));
    let texel = scene.shadow.x;
    let phase = noise * TAU;
    let search = clamp(scene.shadow.y * depth, texel * 3.0, scene.shadow.z);
    var blockers = 0.0;
    var total = 0.0;
    for (var index = 0u; index < search_taps; index++) {
        let probe = uv + vogel(index, search_taps, phase) * search;
        let coordinate = vec2i(clamp(probe * size, vec2f(0.0), size - 1.0));
        let stored = textureLoad(shadow_map, coordinate, 0);
        if (stored < depth) {
            total += stored;
            blockers += 1.0;
        }
    }
    if (blockers == 0.0) {
        return 1.0;
    }
    let blocker = total / blockers;
    let radius = clamp((depth - blocker) * scene.shadow.y, texel * 1.25, scene.shadow.z);
    var lit = 0.0;
    for (var index = 0u; index < filter_taps; index++) {
        let offset = vogel(index, filter_taps, phase + 1.7) * radius;
        lit += textureSampleCompareLevel(shadow_map, shadow_compare, uv + offset, depth);
    }
    return lit / f32(filter_taps);
}
