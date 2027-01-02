const TRACED: bool = true;
const VERTEX_WORDS: u32 = 13u;
const RAY_ANY: u32 = 0x4u;
const CASTS: u32 = 1u;
const SEEN: u32 = 2u;
const ENDLESS: f32 = 1.0e5;
const LEAST_GLINT: f32 = 0.05;
const GLASS_TURNS: u32 = 12u;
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

fn vertex_at(slot: u32, primitive: u32, bary: vec2f) -> MeshIn {
    let first = placed[slot].x + primitive * 3u;
    let shares = vec3f(1.0 - bary.x - bary.y, bary);
    var found = MeshIn();
    for (var turn = 0u; turn < 3u; turn++) {
        let at = (index_words[first + turn] + placed[slot].y) * VERTEX_WORDS;
        let corner = corner_of(at / VERTEX_WORDS);
        found.position += shares[turn] * vec3f(bitcast<f32>(vertex_words[at]), bitcast<f32>(vertex_words[at + 1u]), bitcast<f32>(vertex_words[at + 2u]));
        found.normal += shares[turn] * corner.normal;
        found.uv += shares[turn] * corner.uv;
        found.tangent += shares[turn] * vec4f(bitcast<f32>(vertex_words[at + 8u]), bitcast<f32>(vertex_words[at + 9u]), bitcast<f32>(vertex_words[at + 10u]), bitcast<f32>(vertex_words[at + 11u]));
        found.color += shares[turn] * corner.color;
    }
    return found;
}

struct Skin {
    color: vec3f,
    glow: vec3f,
    metallic: f32,
    roughness: f32,
    reflectance: f32,
}

fn skin_at(slot: u32, primitive: u32, bary: vec2f, corner: Corner, n: vec3f, lod: f32) -> Skin {
    let index = instances[slot].ids & 0xffffu;
    let material = materials[index];
    let color = tint_at(slot, corner, lod);
    let glow_texel = textureSampleLevel(material_maps[index * 2u + 1u], linear_repeat, corner.uv, lod).rgb;
    let glow = glow_texel * material.emissive * material.emissive_strength
        + unpack_srgb(instances[slot].emissive).rgb * unpack2x16float(instances[slot].surface).y;
    if (!HIT_PROGRAMS || material.hit_program == 0u) {
        return Skin(color.rgb, glow, material.metallic, material.roughness, material.reflectance);
    }
    let bare = Surface(
        color, n, n, material.metallic, material.roughness, 1.0, glow, material.alpha_cutoff, material.coat,
        material.coat_roughness, material.coat_ior, material.coat_darkening, material.reflectance, material.transmission,
    );
    let drawn = program_at(material.hit_program, mesh_out(vertex_at(slot, primitive, bary), slot), bare);
    return Skin(drawn.base_color.rgb, drawn.emissive, drawn.metallic, drawn.perceptual_roughness, drawn.reflectance);
}

fn let_through(slot: u32, primitive: u32, bary: vec2f, dice: f32) -> bool {
    let material = instances[slot].ids & 0xffffu;
    let alpha = tint_at(slot, triangle_at(slot, primitive, bary), 0.0).a;
    let dithered = (materials[material].flags & FLAG_DITHERED) != 0u;
    return alpha < select(materials[material].alpha_cutoff, max(dice, 1e-4), dithered);
}

fn world_normal(turned: mat4x3f, normal: vec3f) -> vec3f {
    return normalize(vec3f(dot(turned[0], normal), dot(turned[1], normal), dot(turned[2], normal)));
}

fn light_past(origin: vec3f, direction: vec3f, limit: f32, dice: f32) -> vec3f {
    var query: ray_query;
    var kept = vec3f(1.0);
    var crossed = vec3f(0.0);
    rayQueryInitialize(&query, world_rays, RayDesc(RAY_ANY, CASTS, 0.0, limit, origin, direction));
    while (rayQueryProceed(&query)) {
        let maybe = rayQueryGetCandidateIntersection(&query);
        let slot = maybe.instance_custom_data;
        if (GLASS) {
            let material = instances[slot].ids & 0xffffu;
            let clear = materials[material].transmission;
            if (clear > 0.0) {
                let corner = triangle_at(slot, maybe.primitive_index, maybe.barycentrics);
                let cosine = abs(dot(world_normal(maybe.world_to_object, corner.normal), direction));
                let lost = fresnel_of(cosine, materials[material].ior);
                let thin = materials[material].thickness <= 0.0;
                if (thin || maybe.front_face) {
                    kept *= pane_tint(material, tint_at(slot, corner, 0.0).rgb) * clear;
                }
                kept *= select(1.0 - lost, (1.0 - lost) / (1.0 + lost), thin);
                if (!thin) {
                    crossed += materials[material].absorption * select(maybe.t, -maybe.t, maybe.front_face);
                }
                continue;
            }
        }
        if (!let_through(slot, maybe.primitive_index, maybe.barycentrics, dice)) {
            rayQueryConfirmIntersection(&query);
        }
    }
    if (rayQueryGetCommittedIntersection(&query).kind != RAY_QUERY_INTERSECTION_NONE) {
        return vec3f(0.0);
    }
    if (!GLASS) {
        return vec3f(1.0);
    }
    return kept * exp(-max(crossed, vec3f(0.0)));
}

fn open_toward(world: vec3f, facet: vec3f, aim: vec3f, dice: f32) -> vec3f {
    let origin = lifted(world, facet);
    let way = aim - origin;
    let far = length(way);
    if (dot(way, facet) <= 0.0) {
        return vec3f(1.0);
    }
    return light_past(origin, way / far, far * 0.9995, dice);
}

fn sun_open(world: vec3f, geometric: vec3f, facet: vec3f, n_dot_l: f32, view_depth: f32, pixel: vec2f) -> vec3f {
    if (shading.sun_direction.w < 0.5) {
        return vec3f(1.0);
    }
    let u = pair(pixel, 1u);
    let wide = on_disc(u) * shading.trace.x;
    let way = normalize(beside(shading.sun_direction.xyz) * vec3f(wide, 1.0));
    return light_past(lifted(world, facet), way, ENDLESS, u.x);
}

fn lamp_aim(index: u32, world: vec3f, pixel: vec2f, salt: u32) -> vec4f {
    let center = lamps[index].center;
    let radius = lamps[index].half_width;
    let way = center - world;
    let far = length(way);
    let sine = radius / max(far, 1e-9);
    if (lamp_shape(index) != LAMP_SPOT || sine <= 0.0 || sine >= 1.0) {
        return vec4f(center, 1.0);
    }
    let u = pair(pixel, salt);
    let rim = sqrt(1.0 - sine * sine);
    let off = u.x * sine * sine / (1.0 + rim);
    let aside = sqrt(off * (2.0 - off));
    let angle = u.y * TAU;
    let direction = beside(way / far) * vec3f(vec2f(cos(angle), sin(angle)) * aside, 1.0 - off);
    let reach = far * (1.0 - off - sqrt(max(sine * sine - aside * aside, 0.0)));
    return vec4f(world + direction * reach, 2.0 / (1.0 + rim));
}

fn lamp_open_from(index: u32, world: vec3f, facet: vec3f, seen: vec3f, u: vec2f) -> vec3f {
    if ((lamps[index].kind & LAMP_SHADOWS) == 0u) {
        return vec3f(1.0);
    }
    let shape = lamp_shape(index);
    let round = on_disc(u);
    var aim = seen;
    if (shape != LAMP_SPOT) {
        let at = select(u * 2.0 - 1.0, round, shape == LAMP_DISC);
        aim += lamps[index].across * (at.x * lamps[index].half_width) + lamps[index].up * (at.y * lamps[index].half_height);
    }
    return open_toward(world, facet, aim, u.x);
}

fn lamp_open(index: u32, world: vec3f, facet: vec3f, seen: vec3f, pixel: vec2f) -> vec3f {
    return lamp_open_from(index, world, facet, seen, pair(pixel, 16u + index));
}

fn point_open(index: u32, world: vec3f, facet: vec3f, pixel: vec2f) -> vec3f {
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
    way: vec3f,
    kept: vec3f,
}

fn glint(n: vec3f, v: vec3f, skin: Skin) -> vec3f {
    let l = shading.sun_direction.xyz;
    let h = normalize(v + l);
    let n_dot_l = max(dot(n, l), 0.0);
    let alpha = max(skin.roughness * skin.roughness, LEAST_GLINT);
    let f0 = mix(vec3f(skin.reflectance), skin.color, skin.metallic);
    let bright = d_ggx(max(dot(n, h), 0.0), alpha) * v_smith_ggx_correlated(max(dot(n, v), 1e-4), n_dot_l, alpha);
    return shading.sun_color.rgb * f_schlick(f0, 1.0, max(dot(v, h), 0.0)) * (bright * n_dot_l);
}

fn light_found(at: vec3f, n: vec3f, v: vec3f, skin: Skin, pixel: vec2f, salt: u32) -> vec3f {
    let color = skin.color;
    let l = shading.sun_direction.xyz;
    let sun = shading.sun_color.rgb * color * (max(dot(n, l), 0.0) / PI) + glint(n, v, skin);
    var weights = luminance(sun);
    let dice = pair(pixel, salt);
    var picked = 0u;
    var seen = vec3f(0.0);
    var chosen = sun;
    var roll = dice.x;
    for (var index = 0u; LAMPS && index < shading.counts.y; index++) {
        let aim = lamp_aim(index, at, pixel, salt + 1u);
        let light = lamp_diffuse(index, n, at, aim) * color;
        let weight = luminance(light);
        weights += weight;
        if (weight > 0.0 && roll * weights < weight) {
            picked = index + 1u;
            seen = aim.xyz;
            chosen = light;
            roll = roll * weights / weight;
        } else if (weights > 0.0) {
            roll = (roll * weights - weight) / max(weights - weight, 1e-20);
        }
    }
    var found = vec3f(0.0);
    let weight = luminance(chosen);
    if (weight > 0.0) {
        var open = vec3f(1.0);
        if (picked > 0u) {
            open = lamp_open_from(picked - 1u, at, n, seen, pair(pixel, salt + 1u));
        } else if (shading.sun_direction.w > 0.5) {
            open = light_past(lifted(at, n), l, ENDLESS, dice.y);
        }
        found = chosen * (open * weights / weight);
    }
    let u = pair(pixel, salt + 2u);
    let round = on_disc(u);
    let way = beside(n) * vec3f(round, sqrt(max(1.0 - u.x, 0.0)));
    let open = light_past(lifted(at, n), way, ENDLESS, dice.y);
    if (any(open > vec3f(0.0))) {
        found += sky_toward(way) * open * color;
    }
    return found;
}

fn tilted(n: vec3f, v: vec3f, alpha: f32, u: vec2f) -> vec3f {
    let into = surface_frame(n, v);
    let eye = into * v;
    let stretched = normalize(vec3f(alpha * eye.xy, eye.z));
    let round = TAU * u.x;
    let z = (1.0 - u.y) * (1.0 + stretched.z) - stretched.z;
    let sin_theta = sqrt(clamp(1.0 - z * z, 0.0, 1.0));
    let cap = vec3f(sin_theta * cos(round), sin_theta * sin(round), z) + stretched;
    return transpose(into) * normalize(vec3f(alpha * cap.xy, max(cap.z, 1e-6)));
}

fn beyond_side(way: vec3f, side: vec3f) -> vec3f {
    return way - side * (2.0 * min(dot(way, side), 0.0));
}

fn look(origin: vec3f, direction: vec3f, inside: vec3f, lod: f32, pixel: vec2f, salt: u32) -> Seen {
    var from_here = origin;
    var seen = Seen(vec3f(0.0), false, direction, vec3f(1.0));
    var medium = inside;
    for (var turn = 0u; turn < select(1u, GLASS_TURNS, GLASS); turn++) {
        var query: ray_query;
        rayQueryInitialize(&query, world_rays, RayDesc(0u, SEEN, 0.0, ENDLESS, from_here, seen.way));
        while (rayQueryProceed(&query)) {
            let maybe = rayQueryGetCandidateIntersection(&query);
            if (!let_through(maybe.instance_custom_data, maybe.primitive_index, maybe.barycentrics, chance(pixel, salt))) {
                rayQueryConfirmIntersection(&query);
            }
        }
        let hit = rayQueryGetCommittedIntersection(&query);
        if (hit.kind == RAY_QUERY_INTERSECTION_NONE) {
            return seen;
        }
        let slot = hit.instance_custom_data;
        let material = instances[slot].ids & 0xffffu;
        let corner = triangle_at(slot, hit.primitive_index, hit.barycentrics);
        var n = world_normal(hit.world_to_object, corner.normal);
        let at = from_here + seen.way * hit.t;
        if (GLASS) {
            let glass = materials[material];
            let solid = glass.thickness > 0.0;
            let leaving = solid && !hit.front_face;
            seen.kept *= exp(-select(medium, glass.absorption, leaving) * hit.t);
            let dice = pair(pixel, 64u + salt * 64u + turn * 2u);
            if (glass.transmission > 0.0 && (glass.transmission >= 1.0 || dice.y < glass.transmission)) {
                n = select(n, -n, !hit.front_face);
                n = normalize(n - seen.way * max(dot(n, seen.way) + 1e-3, 0.0));
                let alpha = glass.roughness * glass.roughness;
                var h = n;
                if (alpha > 1e-3) {
                    h = tilted(n, -seen.way, alpha, pair(pixel, 65u + salt * 64u + turn * 2u));
                }
                let into = select(glass.ior, 1.0 / glass.ior, leaving);
                var returned = fresnel_of(clamp(-dot(seen.way, h), 0.0, 1.0), into);
                returned = select(2.0 * returned / (1.0 + returned), returned, solid);
                let back = reflect(seen.way, h);
                if (dice.x < returned) {
                    seen.way = beyond_side(back, n);
                    from_here = lifted(at, n);
                    continue;
                }
                if (solid) {
                    seen.way = beyond_side(refract(seen.way, h, 1.0 / into), -n);
                    medium = select(glass.absorption, vec3f(0.0), leaving);
                } else {
                    seen.way = beyond_side(back - n * (2.0 * dot(back, n)), -n);
                }
                if (!leaving) {
                    seen.kept *= pane_tint(material, tint_at(slot, corner, lod).rgb);
                }
                from_here = lifted(at, -n);
                continue;
            }
        }
        n = select(n, -n, dot(n, seen.way) > 0.0);
        let skin = skin_at(slot, hit.primitive_index, hit.barycentrics, corner, n, lod);
        let light = (light_found(at, n, -seen.way, skin, pixel, salt + 1u) + skin.glow) * seen.kept;
        seen.light = light * min(1.0, shading.trace.y / max(luminance(light), 1e-6));
        seen.hit = true;
        return seen;
    }
    return seen;
}

fn seen_or_sky(seen: Seen, lod: f32) -> vec3f {
    if (seen.hit) {
        return seen.light;
    }
    let sky = textureSampleLevel(specular_cube, linear_clamp, rotate_environment(seen.way, shading.rotation), lod).rgb;
    return sky * seen.kept * shading.environment.y;
}

fn reflection(world: vec3f, n: vec3f, facet: vec3f, v: vec3f, alpha: f32, pixel: vec2f, salt: u32) -> vec3f {
    let way = beyond_side(reflect(-v, tilted(n, v, alpha, pair(pixel, salt))), facet);
    let roughness = sqrt(alpha);
    let seen = look(lifted(world, facet), way, vec3f(0.0), 1.0 + 5.0 * roughness, pixel, salt + 1u);
    return seen_or_sky(seen, shading.environment.w * roughness * 0.5);
}

fn beyond_glass(material: u32, world: vec3f, n: vec3f, facet: vec3f, v: vec3f, alpha: f32, pixel: vec2f) -> vec3f {
    let glass = materials[material];
    let h = tilted(n, v, alpha, pair(pixel, 48u));
    let roughness = sqrt(alpha);
    var way = refract(-v, h, 1.0 / glass.ior);
    var inside = glass.absorption;
    if (glass.thickness <= 0.0) {
        let back = reflect(-v, h);
        way = back - n * (2.0 * dot(back, n));
        inside = vec3f(0.0);
    }
    let seen = look(lifted(world, -facet), beyond_side(way, -facet), inside, 5.0 * roughness, pixel, 49u);
    return seen_or_sky(seen, shading.environment.w * roughness * 0.5);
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
    way = beyond_side(way, facet);
    var seen = look(lifted(world, facet), way, vec3f(0.0), 5.0, pixel, 4u);
    if (!seen.hit) {
        seen.light = sky_toward(seen.way) * seen.kept;
    }
    return seen;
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
    let coat = mix(dfg.x, dfg.y, shaded.coat_f0) * shaded.coat;
    return base * (1.0 - coat) + reflection(world, shaded.coat_normal, facet, v, shaded.coat_alpha, pixel, 12u) * coat;
}
