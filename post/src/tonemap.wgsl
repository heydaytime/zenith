struct TonemapParams {
    exposure: f32,
    bloom_strength: f32,
    curve: u32,
    vignette: f32,
    dither: f32,
    srgb_target: u32,
    pad0: f32,
    pad1: f32,
}

@group(1) @binding(0) var scene: texture_2d<f32>;
@group(1) @binding(1) var bloom: texture_2d<f32>;
@group(1) @binding(2) var<uniform> params: TonemapParams;

@fragment
fn tonemap(in: FullscreenOut) -> @location(0) vec4f {
    let hdr = textureSampleLevel(scene, linear_clamp, in.uv, 0.0).rgb;
    let glow = textureSampleLevel(bloom, linear_clamp, in.uv, 0.0).rgb;
    var color = mix(hdr, glow, params.bloom_strength) * params.exposure;
    let centered = in.uv - vec2f(0.5);
    color *= clamp(1.0 - dot(centered, centered) * params.vignette, 0.0, 1.0);
    if (params.curve == 0u) {
        color = agx(color);
    } else if (params.curve == 1u) {
        color = pbr_neutral(color);
    }
    var encoded = srgb_encode(clamp(color, vec3f(0.0), vec3f(1.0)));
    let noise = triangular_noise(vec2u(in.position.xy), u32(frame.time.z));
    encoded += vec3f(noise * params.dither / 255.0);
    if (params.srgb_target == 1u) {
        return vec4f(srgb_decode(encoded), 1.0);
    }
    return vec4f(encoded, 1.0);
}
