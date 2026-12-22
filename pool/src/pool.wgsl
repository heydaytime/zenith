struct Touch {
    at: vec2f,
    radius: f32,
    push: f32,
}

@group(1) @binding(0) var pool: texture_2d<f32>;
@group(1) @binding(1) var<uniform> touch: Touch;

const WAVE_SPEED: f32 = 0.24;
const DAMPING: f32 = 0.5;
const DEPTH: f32 = 0.16;

fn square(uv: vec2f) -> vec2f {
    return uv * vec2f(frame.viewport.x / frame.viewport.y, 1.0);
}

fn water(uv: vec2f, x: f32, y: f32) -> vec2f {
    let texel = 1.0 / vec2f(textureDimensions(pool));
    return textureSampleLevel(pool, linear_clamp, uv + vec2f(x, y) * texel, 0.0).xy;
}

@fragment
fn move_water(in: FullscreenOut) -> @location(0) vec4f {
    let here = water(in.uv, 0.0, 0.0);
    let sides = water(in.uv, -1.0, 0.0).x + water(in.uv, 1.0, 0.0).x
        + water(in.uv, 0.0, -1.0).x + water(in.uv, 0.0, 1.0).x;
    let corners = water(in.uv, -1.0, -1.0).x + water(in.uv, 1.0, -1.0).x
        + water(in.uv, -1.0, 1.0).x + water(in.uv, 1.0, 1.0).x;
    let cells = f32(textureDimensions(pool).y);
    let curve = (4.0 * sides + corners - 20.0 * here.x) / 6.0 * cells * cells;

    let away = square(in.uv - touch.at);
    let near = dot(away, away) / max(touch.radius * touch.radius, 1e-6);
    let push = touch.push * (1.0 - near) * exp(-near);

    let dt = min(frame.time.y, 1.0 / 60.0);
    let speed = (here.y + WAVE_SPEED * WAVE_SPEED * curve * dt + push) * exp(-DAMPING * dt);
    return vec4f(here.x + speed * dt, speed, 0.0, 1.0);
}

fn smooth_height(uv: vec2f) -> f32 {
    let grid = vec2f(textureDimensions(pool));
    let at = uv * grid - 0.5;
    let f = fract(at);
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = f * f * (0.5 * f - 1.0) + 2.0 / 3.0;
    let w3 = f * f * f / 6.0;
    let low = w0 + w1;
    let a = (floor(at) - 0.5 + w1 / low) / grid;
    let b = (floor(at) + 1.5 + w3 / (1.0 - low)) / grid;
    let upper = mix(water(vec2f(b.x, a.y), 0.0, 0.0).x, water(a, 0.0, 0.0).x, low.x);
    let lower = mix(water(b, 0.0, 0.0).x, water(vec2f(a.x, b.y), 0.0, 0.0).x, low.x);
    return mix(lower, upper, low.y);
}

fn swell(p: vec2f) -> f32 {
    let t = frame.time.x;
    var height = 0.0;
    for (var i = 0u; i < 7u; i += 1u) {
        let turn = 2.39996 * f32(i);
        let length = 11.0 + 5.0 * f32(i);
        let along = dot(p, vec2f(cos(turn), sin(turn)));
        height += sin(along * length + t * sqrt(length) * 0.35 + f32(i) * 1.7) / (length * length);
    }
    return height * 0.9;
}

fn surface(uv: vec2f, x: f32, y: f32) -> f32 {
    let at = uv + vec2f(x, y) / vec2f(textureDimensions(pool));
    return smooth_height(at) + swell(square(at));
}

fn tiles(at: vec2f) -> vec3f {
    let scaled = at * 8.0;
    let edge = 0.5 - abs(fract(scaled) - 0.5);
    let width = 8.0 * frame.viewport.w;
    let line = 1.0 - smoothstep(0.012, 0.012 + 1.5 * width, min(edge.x, edge.y));
    let glaze = hash_unit(pcg(u32(floor(scaled.x) + 64.0)) + u32(floor(scaled.y) + 64.0));
    return mix(vec3f(0.36, 0.70, 0.74) + 0.04 * glaze, vec3f(0.74, 0.90, 0.90), 0.7 * line);
}

@fragment
fn light_pool(in: FullscreenOut) -> @location(0) vec4f {
    let cells = f32(textureDimensions(pool).y);
    let here = surface(in.uv, 0.0, 0.0);
    let left = surface(in.uv, -1.0, 0.0);
    let right = surface(in.uv, 1.0, 0.0);
    let above = surface(in.uv, 0.0, -1.0);
    let below = surface(in.uv, 0.0, 1.0);
    let twist = surface(in.uv, 1.0, 1.0) - surface(in.uv, 1.0, -1.0)
        - surface(in.uv, -1.0, 1.0) + surface(in.uv, -1.0, -1.0);

    let slope = vec2f(right - left, below - above) * 0.5 * cells;
    let bend = vec2f(left + right - 2.0 * here, above + below - 2.0 * here) * cells * cells * DEPTH;
    let shear = 0.25 * twist * cells * cells * DEPTH;
    let spread = (1.0 + bend.x) * (1.0 + bend.y) - shear * shear;
    let light = min(1.0 / max(abs(spread), 0.05), 3.0);

    let lit = tiles(square(in.uv) + slope * DEPTH) * mix(vec3f(0.62, 0.72, 0.76), vec3f(1.0), light * 0.8);
    let sparkle = vec3f(0.30, 0.17, 0.14) * smoothstep(1.2, 3.0, light);
    return vec4f(min(lit + sparkle, vec3f(1.0)), 1.0);
}
