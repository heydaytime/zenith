struct MapUniform {
    center: vec2f,
    pixel_uv: vec2f,
    half_screen: vec2f,
    probe_scale: f32,
    probe_shown: f32,
    background: vec4f,
}

@group(1) @binding(0) var<uniform> map: MapUniform;

@group(3) @binding(0) var probe_png: texture_2d<f32>;
@group(3) @binding(1) var probe_webp: texture_2d<f32>;
@group(3) @binding(2) var probe_color: texture_2d<f32>;
@group(3) @binding(3) var probe_layers: texture_2d_array<f32>;

const PROBE_SIZE: vec2i = vec2i(5, 3);
const PROBE_PATCHES: i32 = 8;
const PROBE_GAP: i32 = 8;
const PROBE_LAYER: i32 = 1;
const PROBE_ORIGIN: vec2i = vec2i(2, 1);

@fragment
fn fs_map(in: FullscreenOut) -> @location(0) vec4f {
    let offset = in.position.xy - map.half_screen;
    let uv = map.center + offset * map.pixel_uv;
    if (uv.y < 0.0 || uv.y > 1.0) {
        return map.background;
    }
    let color = vt_sample(uv, vec2f(map.pixel_uv.x, 0.0), vec2f(0.0, map.pixel_uv.y));
    return vec4f(srgb_encode(color.rgb), 1.0);
}

@fragment
fn fs_probe(in: FullscreenOut) -> @location(0) vec4f {
    let scale = i32(map.probe_scale);
    let pixel = vec2i(floor(in.position.xy)) - vec2i(PROBE_GAP);
    let stride = PROBE_SIZE.x * scale + PROBE_GAP;
    let cell = pixel.x / stride;
    let texel = vec2i(pixel.x - cell * stride, pixel.y) / scale;
    if (pixel.x < 0 || pixel.y < 0 || cell >= PROBE_PATCHES || texel.x >= PROBE_SIZE.x || texel.y >= PROBE_SIZE.y) {
        discard;
    }
    let source = cell / 2;
    var value: vec4f;
    if (source == 0) {
        value = textureLoad(probe_png, texel, 0);
    } else if (source == 1) {
        value = textureLoad(probe_webp, texel, 0);
    } else if (source == 2) {
        let linear = textureLoad(probe_color, texel, 0);
        value = vec4f(srgb_encode(linear.rgb), linear.a);
    } else {
        value = textureLoad(probe_layers, texel + PROBE_ORIGIN, PROBE_LAYER, 0);
    }
    if (cell % 2 == 1) {
        return vec4f(vec3f(value.a), 1.0);
    }
    return vec4f(value.rgb, 1.0);
}
