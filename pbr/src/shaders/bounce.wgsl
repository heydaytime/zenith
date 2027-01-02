const BOUNCED: bool = true;
const FARTHEST: f32 = 6.0e4;
const SETTLE_STEP: i32 = 2;

@group(2) @binding(6) var scene_depth: texture_depth_2d;
@group(2) @binding(7) var scene_normals: texture_2d<f32>;

fn bounce_position(pixel: vec2i) -> vec3f {
    return world_at(vec2f(pixel) + 0.5, max(textureLoad(scene_depth, pixel, 0), 1e-9));
}

fn nearer_step(pixel: vec2i, world: vec3f, step: vec2i) -> vec3f {
    let ahead = bounce_position(pixel + step) - world;
    let behind = world - bounce_position(pixel - step);
    return select(ahead, behind, dot(behind, behind) < dot(ahead, ahead));
}

@fragment
fn fs_bounce(in: FullscreenOut) -> @location(0) vec4f {
    let last = vec2i(textureDimensions(scene_depth)) - 1;
    let pixel = min(vec2i(in.position.xy) * 2 + bounce_offset(), last);
    let depth = textureLoad(scene_depth, pixel, 0);
    if (depth <= 0.0) {
        return vec4f(0.0);
    }
    let world = bounce_position(pixel);
    let v = normalize(frame.position.xyz - world);
    let n = normalize((frame.inv_view * vec4f(textureLoad(scene_normals, pixel, 0).xyz, 0.0)).xyz);
    var facet = normalize(cross(nearer_step(pixel, world, vec2i(1, 0)), nearer_step(pixel, world, vec2i(0, 1))));
    facet *= select(-1.0, 1.0, dot(facet, v) > 0.0);
    facet = select(n, facet, dot(facet, n) > 0.2);
    let seen = bounce_ray(world, n, facet, in.position.xy);
    return vec4f(seen.light, select(-1.0, 1.0, seen.hit) * min(frame.position.w / depth, FARTHEST));
}

@group(2) @binding(8) var bounce_found: texture_2d<f32>;

@fragment
fn fs_settle(in: FullscreenOut) -> @location(0) vec4f {
    let here = vec2i(in.position.xy);
    let own = textureLoad(bounce_found, here, 0);
    if (own.a == 0.0) {
        return own;
    }
    let last = vec2i(textureDimensions(bounce_found)) - 1;
    let offset = bounce_offset();
    let pixel = min(here * 2 + offset, vec2i(textureDimensions(scene_depth)) - 1);
    let n = normalize((frame.inv_view * vec4f(textureLoad(scene_normals, pixel, 0).xyz, 0.0)).xyz);
    let corner = vec2f(offset) + 0.5;
    let world = world_at(vec2f(here) * 2.0 + corner, frame.position.w / abs(own.a));
    let near = 8.0 * abs(own.a) * frame.viewport.w / frame.proj[1][1];
    var sum = vec4f(0.0);
    var open = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let texel = clamp(here + vec2i(x, y) * SETTLE_STEP, vec2i(0), last);
            let found = textureLoad(bounce_found, texel, 0);
            if (found.a == 0.0) {
                continue;
            }
            let way = world_at(vec2f(texel) * 2.0 + corner, frame.position.w / abs(found.a)) - world;
            let weight = clamp(1.0 - 5.0 * abs(dot(n, way)) / (length(way) + near), 0.0, 1.0);
            sum += vec4f(found.rgb, 1.0) * weight;
            open += weight * step(found.a, 0.0);
        }
    }
    return vec4f(sum.rgb / sum.a, select(1.0, -1.0, 2.0 * open > sum.a) * abs(own.a));
}
