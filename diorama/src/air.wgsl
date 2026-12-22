@group(2) @binding(0) var paint: texture_2d<f32>;

const LAMP_POOL: f32 = 0.11;
const MOTE_LAYERS: i32 = 3;
const MOTE_STRENGTH: f32 = 0.16;
const VIGNETTE: f32 = 0.16;

fn cell_noise(cell: vec2f, salt: u32) -> f32 {
    let at = vec2u(vec2i(cell) + vec2i(4096));
    return hash_unit(at.x ^ pcg(at.y ^ pcg(salt)));
}

fn motes(point: vec2f) -> f32 {
    var light = 0.0;
    for (var layer = 0; layer < MOTE_LAYERS; layer++) {
        let near = f32(layer + 1) / f32(MOTE_LAYERS);
        let size = 190.0 + 130.0 * near;
        let salt = u32(layer) * 101u + 7u;
        let wind = vec2f(5.0, -7.0) * (0.6 + near) * stage.lamp.w;
        let lean = (stage.turn.xy + stage.turn.zw) * near * 420.0;
        let at = (point - wind - lean) / size;
        let cell = floor(at);
        let there = vec2f(cell_noise(cell, salt), cell_noise(cell, salt + 1u));
        let shown = cell_noise(cell, salt + 2u);
        let radius = 1.4 + 3.4 * near * cell_noise(cell, salt + 3u);
        let away = distance(fract(at), 0.15 + 0.7 * there) * size;
        let breath = 0.6 + 0.4 * sin(stage.lamp.w * (0.5 + shown) + shown * 40.0);
        light += smoothstep(radius, radius * 0.25, away) * step(0.52, shown) * breath * (1.1 - 0.6 * near);
    }
    return light;
}

fn air(in: FullscreenOut) -> vec3f {
    let shown = textureSampleLevel(paint, linear_clamp, in.uv, 0.0).rgb;
    let ndc = vec2f(in.uv.x * 2.0 - 1.0, in.uv.y * 2.0 - 1.0);
    let point = ndc / stage.view.xy + stage.view.zw;
    let lamp = vec2f(-0.35, -0.45) - (stage.turn.xy + stage.turn.zw) * 7.0;
    let pool = 1.0 + LAMP_POOL * (smoothstep(1.7, 0.0, distance(ndc, lamp)) - 0.45);
    let fall = 1.0 - VIGNETTE * smoothstep(0.7, 2.0, dot(ndc, ndc));
    let lit = srgb_decode(shown) * pool * fall;
    return lit + srgb_decode(stage.mote.rgb) * motes(point) * MOTE_STRENGTH;
}

fn dithered(in: FullscreenOut) -> vec3f {
    let encoded = srgb_encode(air(in)) + triangular_noise(vec2u(in.position.xy), 0u) / 255.0;
    return clamp(encoded, vec3f(0.0), vec3f(1.0));
}

@fragment
fn fs_encoded(in: FullscreenOut) -> @location(0) vec4f {
    return vec4f(dithered(in), 1.0);
}

@fragment
fn fs_linear(in: FullscreenOut) -> @location(0) vec4f {
    return vec4f(srgb_decode(dithered(in)), 1.0);
}
