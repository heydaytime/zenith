const TRACED: bool = true;
const VERTEX_WORDS: u32 = 13u;
const RAY_ANY: u32 = 0x4u;
const CASTS: u32 = 1u;
const SEEN: u32 = 2u;
const ENDLESS: f32 = 1.0e5;
const GATHER_TAPS: u32 = 8u;
const GATHER_REACH: f32 = 0.008;

@group(4) @binding(0) var world_rays: acceleration_structure;
@group(4) @binding(1) var<storage, read> vertex_words: array<u32>;
@group(4) @binding(2) var<storage, read> index_words: array<u32>;
@group(4) @binding(3) var<storage, read> placed: array<vec2u>;
@group(4) @binding(4) var material_maps: binding_array<texture_2d<f32>>;

fn along_curve(pixel: vec2u) -> u32 {
    var at = pixel & vec2u(63u);
    var index = 0u;
    for (var half = 32u; half > 0u; half >>= 1u) {
        let far = vec2u((at & vec2u(half)) > vec2u(0u));
        index += half * half * ((3u * far.x) ^ far.y);
        if (far.y == 0u) {
            if (far.x == 1u) {
                at = vec2u(63u) - at;
            }
            at = at.yx;
        }
    }
    return index;
}

fn pair(pixel: vec2f, salt: u32) -> vec2f {
    let index = along_curve(vec2u(pixel)) + 288u * (u32(frame.time.z) & 63u);
    let shift = pcg(salt);
    let steps = vec2u(shift, pcg(shift)) + index * vec2u(3242174889u, 2447445413u);
    return vec2f(steps >> vec2u(8u)) / 16777216.0;
}

fn chance(pixel: vec2f, salt: u32) -> f32 {
    return pair(pixel, salt).x;
}

fn on_disc(u: vec2f) -> vec2f {
    let angle = u.y * TAU;
    return vec2f(cos(angle), sin(angle)) * sqrt(u.x);
}

fn beside(n: vec3f) -> mat3x3f {
    let side = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (side + n.z);
    let b = n.x * n.y * a;
    return mat3x3f(
        vec3f(1.0 + side * n.x * n.x * a, side * b, -side * n.x),
        vec3f(b, side + n.y * n.y * a, -n.y),
        n,
    );
}

fn lifted(world: vec3f, facet: vec3f) -> vec3f {
    let size = max(max(abs(world.x), abs(world.y)), max(abs(world.z), distance(world, frame.position.xyz)));
    return world + facet * (1e-4 + 4e-6 * size);
}

struct Corner {
    normal: vec3f,
    uv: vec2f,
    color: vec4f,
}

fn corner_of(index: u32) -> Corner {
    let at = index * VERTEX_WORDS;
    return Corner(
        vec3f(bitcast<f32>(vertex_words[at + 3u]), bitcast<f32>(vertex_words[at + 4u]), bitcast<f32>(vertex_words[at + 5u])),
        vec2f(bitcast<f32>(vertex_words[at + 6u]), bitcast<f32>(vertex_words[at + 7u])),
        unpack4x8unorm(vertex_words[at + 12u]),
    );
}

fn triangle_at(slot: u32, primitive: u32, bary: vec2f) -> Corner {
    let first = placed[slot].x + primitive * 3u;
    let base = placed[slot].y;
    let a = corner_of(index_words[first] + base);
    let b = corner_of(index_words[first + 1u] + base);
    let c = corner_of(index_words[first + 2u] + base);
    let w = 1.0 - bary.x - bary.y;
    return Corner(
        a.normal * w + b.normal * bary.x + c.normal * bary.y,
        a.uv * w + b.uv * bary.x + c.uv * bary.y,
        a.color * w + b.color * bary.x + c.color * bary.y,
    );
}

fn tint_at(slot: u32, corner: Corner, lod: f32) -> vec4f {
    let material = instances[slot].ids & 0xffffu;
    let texel = textureSampleLevel(material_maps[material * 2u], linear_repeat, corner.uv, lod);
    return texel * materials[material].base_color * unpack_srgb(instances[slot].base_color) * corner.color;
}

fn let_through(slot: u32, primitive: u32, bary: vec2f, dice: f32) -> bool {
    let material = instances[slot].ids & 0xffffu;
    let alpha = tint_at(slot, triangle_at(slot, primitive, bary), 0.0).a;
    let dithered = (materials[material].flags & FLAG_DITHERED) != 0u;
    return alpha < select(materials[material].alpha_cutoff, max(dice, 1e-4), dithered);
}

fn shadowed(origin: vec3f, direction: vec3f, limit: f32, dice: f32) -> bool {
    var query: ray_query;
    rayQueryInitialize(&query, world_rays, RayDesc(RAY_ANY, CASTS, 0.0, limit, origin, direction));
    while (rayQueryProceed(&query)) {
        let maybe = rayQueryGetCandidateIntersection(&query);
        if (!let_through(maybe.instance_custom_data, maybe.primitive_index, maybe.barycentrics, dice)) {
            rayQueryConfirmIntersection(&query);
        }
    }
    return rayQueryGetCommittedIntersection(&query).kind != RAY_QUERY_INTERSECTION_NONE;
}

fn open_toward(world: vec3f, facet: vec3f, aim: vec3f, dice: f32) -> f32 {
    let origin = lifted(world, facet);
    let way = aim - origin;
    let far = length(way);
    if (dot(way, facet) <= 0.0) {
        return 1.0;
    }
    return select(1.0, 0.0, shadowed(origin, way / far, far * 0.9995, dice));
}

fn sun_open(world: vec3f, geometric: vec3f, facet: vec3f, n_dot_l: f32, view_depth: f32, pixel: vec2f) -> f32 {
    if (shading.sun_direction.w < 0.5) {
        return 1.0;
    }
    let u = pair(pixel, 1u);
    let wide = on_disc(u) * shading.trace.x;
    let way = normalize(beside(shading.sun_direction.xyz) * vec3f(wide, 1.0));
    return select(1.0, 0.0, shadowed(lifted(world, facet), way, ENDLESS, u.x));
}

fn lamp_open_from(index: u32, world: vec3f, facet: vec3f, u: vec2f) -> f32 {
    if ((lamps[index].kind & LAMP_SHADOWS) == 0u) {
        return 1.0;
    }
    let shape = lamp_shape(index);
    let round = on_disc(u);
    var aim = lamps[index].center;
    if (shape == LAMP_SPOT) {
        aim += beside(normalize(aim - world)) * vec3f(round * lamps[index].half_width, 0.0);
    } else {
        let at = select(u * 2.0 - 1.0, round, shape == LAMP_DISC);
        aim += lamps[index].across * (at.x * lamps[index].half_width) + lamps[index].up * (at.y * lamps[index].half_height);
    }
    return open_toward(world, facet, aim, u.x);
}

fn lamp_open(index: u32, world: vec3f, facet: vec3f, pixel: vec2f) -> f32 {
    return lamp_open_from(index, world, facet, pair(pixel, 16u + index));
}

fn point_open(index: u32, world: vec3f, facet: vec3f, pixel: vec2f) -> f32 {
    let u = pair(pixel, 2u);
    let center = lights[index].position;
    let aim = center + beside(normalize(center - world)) * vec3f(on_disc(u) * lights[index].source_radius, 0.0);
    return open_toward(world, facet, aim, u.x);
}

fn sky_toward(direction: vec3f) -> vec3f {
    let c = rotate_environment(direction, shading.rotation);
    var result = sh[0].rgb * 0.282095;
    result += (sh[1].rgb * c.y + sh[2].rgb * c.z + sh[3].rgb * c.x) * (0.488603 * 1.5);
    result += (sh[4].rgb * (c.x * c.y) + sh[5].rgb * (c.y * c.z) + sh[7].rgb * (c.x * c.z)) * (1.092548 * 4.0);
    result += sh[6].rgb * ((3.0 * c.z * c.z - 1.0) * 0.315392 * 4.0);
    result += sh[8].rgb * ((c.x * c.x - c.y * c.y) * 0.546274 * 4.0);
    return max(result, vec3f(0.0)) * shading.environment.x;
}

struct Seen {
    light: vec3f,
    hit: bool,
}

fn light_found(at: vec3f, n: vec3f, pixel: vec2f, salt: u32) -> vec3f {
    let l = shading.sun_direction.xyz;
    let sun = shading.sun_color.rgb * (max(dot(n, l), 0.0) / PI);
    var weights = luminance(sun);
    let dice = pair(pixel, salt);
    var picked = 0u;
    var chosen = sun;
    var roll = dice.x;
    for (var index = 0u; LAMPS && index < shading.counts.y; index++) {
        let light = lamp_diffuse(index, n, at);
        let weight = luminance(light);
        weights += weight;
        if (weight > 0.0 && roll * weights < weight) {
            picked = index + 1u;
            chosen = light;
            roll = roll * weights / weight;
        } else if (weights > 0.0) {
            roll = (roll * weights - weight) / max(weights - weight, 1e-20);
        }
    }
    var found = vec3f(0.0);
    let weight = luminance(chosen);
    if (weight > 0.0) {
        var open = 1.0;
        if (picked > 0u) {
            open = lamp_open_from(picked - 1u, at, n, pair(pixel, salt + 1u));
        } else if (shading.sun_direction.w > 0.5) {
            open = select(1.0, 0.0, shadowed(lifted(at, n), l, ENDLESS, dice.y));
        }
        found = chosen * (open * weights / weight);
    }
    let u = pair(pixel, salt + 2u);
    let round = on_disc(u);
    let way = beside(n) * vec3f(round, sqrt(max(1.0 - u.x, 0.0)));
    if (!shadowed(lifted(at, n), way, ENDLESS, dice.y)) {
        found += sky_toward(way);
    }
    return found;
}

fn look(origin: vec3f, direction: vec3f, lod: f32, pixel: vec2f, salt: u32) -> Seen {
    var query: ray_query;
    rayQueryInitialize(&query, world_rays, RayDesc(0u, SEEN, 0.0, ENDLESS, origin, direction));
    while (rayQueryProceed(&query)) {
        let maybe = rayQueryGetCandidateIntersection(&query);
        if (!let_through(maybe.instance_custom_data, maybe.primitive_index, maybe.barycentrics, chance(pixel, salt))) {
            rayQueryConfirmIntersection(&query);
        }
    }
    let hit = rayQueryGetCommittedIntersection(&query);
    if (hit.kind == RAY_QUERY_INTERSECTION_NONE) {
        return Seen(vec3f(0.0), false);
    }
    let slot = hit.instance_custom_data;
    let material = instances[slot].ids & 0xffffu;
    let corner = triangle_at(slot, hit.primitive_index, hit.barycentrics);
    let turned = hit.world_to_object;
    var n = normalize(vec3f(dot(turned[0], corner.normal), dot(turned[1], corner.normal), dot(turned[2], corner.normal)));
    n = select(n, -n, dot(n, direction) > 0.0);
    let color = tint_at(slot, corner, lod).rgb;
    let glow_texel = textureSampleLevel(material_maps[material * 2u + 1u], linear_repeat, corner.uv, lod).rgb;
    let glow = glow_texel * materials[material].emissive * materials[material].emissive_strength
        + unpack_srgb(instances[slot].emissive).rgb * unpack2x16float(instances[slot].surface).y;
    let at = origin + direction * hit.t;
    let light = color * light_found(at, n, pixel, salt + 1u) + glow;
    return Seen(light * min(1.0, shading.trace.y / max(luminance(light), 1e-6)), true);
}

fn mirrored(n: vec3f, v: vec3f, alpha: f32, u: vec2f) -> vec3f {
    let into = surface_frame(n, v);
    let eye = into * v;
    let stretched = normalize(vec3f(alpha * eye.xy, eye.z));
    let round = TAU * u.x;
    let z = (1.0 - u.y) * (1.0 + stretched.z) - stretched.z;
    let sin_theta = sqrt(clamp(1.0 - z * z, 0.0, 1.0));
    let cap = vec3f(sin_theta * cos(round), sin_theta * sin(round), z) + stretched;
    let h = normalize(vec3f(alpha * cap.xy, max(cap.z, 1e-6)));
    return transpose(into) * reflect(-eye, h);
}

fn reflection(world: vec3f, n: vec3f, facet: vec3f, v: vec3f, alpha: f32, pixel: vec2f, salt: u32) -> vec3f {
    var way = mirrored(n, v, alpha, pair(pixel, salt));
    way -= facet * (2.0 * min(dot(way, facet), 0.0));
    let roughness = sqrt(alpha);
    let seen = look(lifted(world, facet), way, 1.0 + 5.0 * roughness, pixel, salt + 1u);
    if (seen.hit) {
        return seen.light;
    }
    let lod = shading.environment.w * roughness * 0.5;
    return textureSampleLevel(specular_cube, linear_clamp, rotate_environment(way, shading.rotation), lod).rgb * shading.environment.y;
}

fn bounce_offset() -> vec2i {
    let turn = u32(frame.time.z);
    return vec2i(vec2u((turn ^ (turn >> 1u)) & 1u, turn & 1u));
}

fn world_at(pixel: vec2f, depth: f32) -> vec3f {
    let uv = pixel * frame.viewport.zw;
    let world = frame.inv_view_proj * vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    return world.xyz / world.w;
}

fn bounce_ray(world: vec3f, n: vec3f, facet: vec3f, pixel: vec2f) -> Seen {
    let u = pair(pixel, 3u);
    var way = beside(n) * vec3f(on_disc(u), sqrt(max(1.0 - u.x, 0.0)));
    way -= facet * (2.0 * min(dot(way, facet), 0.0));
    let seen = look(lifted(world, facet), way, 5.0, pixel, 4u);
    return Seen(select(sky_toward(way), seen.light, seen.hit), seen.hit);
}

struct Gathered {
    light: vec3f,
    open: f32,
}

fn gathered(world: vec3f, n: vec3f, facet: vec3f, pixel: vec2f) -> Gathered {
    let last = vec2i(textureDimensions(screen_occlusion)) - 1;
    let offset = vec2f(bounce_offset());
    let center = (pixel - 0.5 - offset) * 0.5;
    let spin = pair(pixel, 6u);
    let reach = GATHER_REACH * frame.viewport.y;
    let near = 8.0 * distance(world, frame.position.xyz) * frame.viewport.w / frame.proj[1][1];
    var sum = vec4f(0.0);
    var open = 0.0;
    for (var tap = 0u; tap < GATHER_TAPS; tap++) {
        let share = (f32(tap) + spin.x) / f32(GATHER_TAPS);
        let angle = f32(tap) * GOLDEN_ANGLE + spin.y * TAU;
        let texel = clamp(vec2i(round(center + vec2f(cos(angle), sin(angle)) * (sqrt(share) * reach))), vec2i(0), last);
        let found = textureLoad(screen_occlusion, texel, 0);
        if (found.a == 0.0) {
            continue;
        }
        let way = world_at(vec2f(texel) * 2.0 + offset + 0.5, frame.position.w / abs(found.a)) - world;
        let weight = (1.0 - 0.7 * share) * clamp(1.0 - 5.0 * abs(dot(facet, way)) / (length(way) + near), 0.0, 1.0);
        sum += vec4f(found.rgb, 1.0) * weight;
        open += weight * step(found.a, 0.0);
    }
    if (sum.a < 0.5) {
        let seen = bounce_ray(world, n, facet, pixel);
        return Gathered(seen.light, select(1.0, 0.0, seen.hit));
    }
    return Gathered(sum.rgb / sum.a, open / sum.a);
}

fn surroundings(shaded: Shaded, n: vec3f, geometric: vec3f, facet: vec3f, v: vec3f, world: vec3f, pixel: vec2f, occlusion: f32) -> vec3f {
    if (!BOUNCED) {
        return image_lighting(shaded, n, geometric, v, occlusion * ambient_occlusion(pixel));
    }
    if (shading.trace.z < 0.5) {
        return image_lighting(shaded, n, geometric, v, occlusion);
    }
    let response = mix(shaded.dfg.xxx, shaded.dfg.yyy, shaded.f0);
    let around = gathered(world, n, facet, pixel);
    var shine: vec3f;
    if (shaded.perceptual_roughness < shading.trace.w) {
        shine = reflection(world, n, facet, v, shaded.alpha, pixel, 8u);
    } else {
        let dominant = normalize(mix(reflect(-v, n), n, shaded.alpha * shaded.alpha));
        let lod = shading.environment.w * shaded.perceptual_roughness;
        let clear = textureSampleLevel(specular_cube, linear_clamp, rotate_environment(dominant, shading.rotation), lod).rgb;
        shine = mix(around.light, clear * shading.environment.y, around.open);
    }
    let base = (around.light * shaded.diffuse_color * (vec3f(1.0) - response) + shine * response * shaded.energy_compensation) * occlusion;
    if (shaded.coat <= 0.0) {
        return base;
    }
    let n_dot_v = max(dot(shaded.coat_normal, v), 1e-4);
    let dfg = textureSampleLevel(dfg_lut, linear_clamp, vec2f(n_dot_v, sqrt(shaded.coat_alpha)), 0.0).xy;
    let coat = mix(dfg.x, dfg.y, 0.04) * shaded.coat;
    return base * (1.0 - coat) + reflection(world, shaded.coat_normal, facet, v, shaded.coat_alpha, pixel, 12u) * coat;
}
