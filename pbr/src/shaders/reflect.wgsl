@group(1) @binding(0) var scene_color: texture_2d<f32>;
@group(1) @binding(1) var scene_depth: texture_depth_2d;
@group(1) @binding(2) var scene_normals: texture_2d<f32>;
@group(1) @binding(3) var traced: texture_2d<f32>;

@group(3) @binding(0) var<uniform> shading: Shading;
@group(3) @binding(5) var specular_cube: texture_cube<f32>;
@group(3) @binding(7) var dfg_lut: texture_2d<f32>;

const STEPS: u32 = 16u;
const REFINE: u32 = 4u;
const FIRST_STEP: f32 = 0.06;
const GROWTH: f32 = 1.35;
const BLUR: f32 = 1.5;
const THICKNESS: vec2f = vec2f(0.03, 0.012);
const VISIBLE: f32 = 0.03;
const CALM: f32 = 0.7;
const LEVEL: vec2f = vec2f(0.8, 0.95);
const FADE_ROUGHNESS: vec2f = vec2f(0.22, 0.4);

fn reflect_noise(pixel: vec2f, salt: f32) -> f32 {
    let shifted = pixel + (5.588238 + salt) * (frame.time.z % 64.0);
    return fract(52.9829189 * fract(dot(shifted, vec2f(0.06711056, 0.00583715))));
}

fn view_position(uv: vec2f, depth: f32) -> vec3f {
    let ndc = vec2f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let point = frame.inv_proj * vec4f(ndc, depth, 1.0);
    return point.xyz / point.w;
}

struct Ray {
    clip: vec4f,
    clip_step: vec4f,
    depth: f32,
    depth_step: f32,
    size: vec2f,
}

fn screen_at(ray: Ray, t: f32) -> vec3f {
    let clip = ray.clip + ray.clip_step * t;
    let ndc = clip.xy / clip.w;
    return vec3f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5, ray.depth + ray.depth_step * t);
}

fn scene_distance(ray: Ray, uv: vec2f) -> f32 {
    let texel = vec2i(clamp(uv * ray.size, vec2f(0.0), ray.size - 1.0));
    return frame.position.w / max(textureLoad(scene_depth, texel, 0), 1.0e-9);
}

struct Hit {
    uv: vec2f,
    found: f32,
    distance: f32,
}

fn march(origin: vec3f, direction: vec3f, jitter: f32) -> Hit {
    let ray = Ray(
        frame.proj * vec4f(origin, 1.0),
        frame.proj * vec4f(direction, 0.0),
        -origin.z,
        -direction.z,
        vec2f(textureDimensions(scene_depth)),
    );
    var hit: Hit;
    hit.found = 0.0;
    var behind = 0.0;
    var travelled = FIRST_STEP * (0.5 + jitter);
    var step = FIRST_STEP;
    var last = 0.0;
    for (var index = 0u; index < STEPS; index++) {
        let screen = screen_at(ray, travelled);
        if (any(screen.xy < vec2f(0.0)) || any(screen.xy > vec2f(1.0)) || screen.z <= 0.0) {
            return hit;
        }
        let gap = screen.z - scene_distance(ray, screen.xy);
        if (gap > 0.0 && gap < THICKNESS.x + THICKNESS.y * screen.z) {
            behind = travelled;
            break;
        }
        last = travelled;
        step *= GROWTH;
        travelled += step;
    }
    if (behind == 0.0) {
        return hit;
    }
    var low = last;
    var high = behind;
    for (var index = 0u; index < REFINE; index++) {
        let middle = 0.5 * (low + high);
        let screen = screen_at(ray, middle);
        if (screen.z > scene_distance(ray, screen.xy)) {
            high = middle;
        } else {
            low = middle;
        }
    }
    let screen = screen_at(ray, high);
    let edge = min(min(screen.x, 1.0 - screen.x), min(screen.y, 1.0 - screen.y));
    let facing = textureLoad(scene_normals, vec2i(clamp(screen.xy * ray.size, vec2f(0.0), ray.size - 1.0)), 0).xyz;
    hit.uv = screen.xy;
    hit.distance = high;
    hit.found = smoothstep(0.0, 0.08, edge) * smoothstep(0.25, -0.05, dot(facing, direction));
    return hit;
}

struct Mirror {
    origin: vec3f,
    r: vec3f,
    roughness: f32,
    visible: f32,
}

fn mirror_at(texel: vec2i, size: vec2f) -> Mirror {
    var mirror: Mirror;
    mirror.visible = 0.0;
    let depth = textureLoad(scene_depth, texel, 0);
    let surface = textureLoad(scene_normals, texel, 0);
    mirror.roughness = surface.w;
    if (depth <= 0.0 || surface.w >= FADE_ROUGHNESS.y || dot(surface.xyz, surface.xyz) < 0.5) {
        return mirror;
    }
    mirror.origin = view_position((vec2f(texel) + 0.5) / size, depth);
    let v = normalize(-mirror.origin);
    let up = (frame.view * vec4f(0.0, 1.0, 0.0, 0.0)).xyz;
    let detailed = normalize(surface.xyz);
    let level = smoothstep(LEVEL.x, LEVEL.y, dot(detailed, up));
    let n = normalize(mix(detailed, up, CALM));
    mirror.r = reflect(-v, n);
    let n_dot_v = max(dot(detailed, v), 1.0e-4);
    let dfg = textureSampleLevel(dfg_lut, linear_clamp, vec2f(n_dot_v, surface.w), 0.0).xy;
    let response = 0.04 * dfg.x + dfg.y;
    mirror.visible = response * level * smoothstep(0.55, 0.1, mirror.r.z) * (1.0 - smoothstep(FADE_ROUGHNESS.x, FADE_ROUGHNESS.y, surface.w));
    mirror.origin += n * (0.01 + 0.002 * -mirror.origin.z);
    return mirror;
}

const TRACE_OFFSETS: array<vec2i, 4> = array<vec2i, 4>(vec2i(0, 0), vec2i(1, 1), vec2i(1, 0), vec2i(0, 1));

@fragment
fn fs_trace(in: FullscreenOut) -> @location(0) vec4f {
    let size = vec2i(textureDimensions(scene_depth));
    let texel = min(vec2i(in.position.xy) * 2 + TRACE_OFFSETS[u32(frame.time.z) % 4u], size - 1);
    let mirror = mirror_at(texel, vec2f(size));
    if (mirror.visible < VISIBLE) {
        return vec4f(0.0);
    }
    let hit = march(mirror.origin, mirror.r, reflect_noise(in.position.xy, 3.1));
    return vec4f(hit.uv, hit.found, hit.distance);
}

@fragment
fn fs_reflect(in: FullscreenOut) -> @location(0) vec4f {
    let pixel = in.position.xy;
    let texel = vec2i(pixel);
    let base = textureLoad(scene_color, texel, 0);
    let size = textureDimensions(scene_depth);
    let mirror = mirror_at(texel, vec2f(size));
    if (mirror.visible < VISIBLE) {
        return base;
    }
    let half = vec2i(textureDimensions(traced)) - 1;
    let hit = textureLoad(traced, min(texel / 2, half), 0);
    if (hit.z <= 0.0) {
        return base;
    }
    let world_r = (frame.inv_view * vec4f(mirror.r, 0.0)).xyz;
    let lod = shading.environment.w * mirror.roughness;
    let environment = textureSampleLevel(specular_cube, linear_clamp, rotate_environment(world_r, shading.rotation), lod).rgb * shading.environment.y;
    let spread = mirror.roughness * mirror.roughness * hit.w / max(-mirror.origin.z, 0.5) * BLUR;
    let angle = TAU * reflect_noise(pixel, 1.7);
    let axis = vec2f(cos(angle), sin(angle)) * spread * vec2f(f32(size.y) / f32(size.x), 1.0);
    let reflected = 0.5 * (
        textureSampleLevel(scene_color, linear_clamp, hit.xy + axis, 0.0).rgb +
        textureSampleLevel(scene_color, linear_clamp, hit.xy - axis, 0.0).rgb
    );
    return vec4f(max(base.rgb + (reflected - environment) * mirror.visible * hit.z, vec3f(0.0)), base.a);
}
