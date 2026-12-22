struct FinishParams {
    white_balance: vec4f,
    lift: vec4f,
    power: vec4f,
    gain: vec4f,
    exposure: f32,
    bloom_strength: f32,
    curve: u32,
    vignette: f32,
    dither: f32,
    srgb_target: u32,
    final_output: u32,
    grain: f32,
    grain_size: f32,
    chromatic: f32,
    saturation: f32,
    graded: u32,
}

@group(1) @binding(0) var scene: texture_2d<f32>;
@group(1) @binding(1) var bloom: texture_2d<f32>;
@group(1) @binding(2) var<uniform> params: FinishParams;

fn scene_tap(uv: vec2f) -> vec3f {
    return textureSampleLevel(scene, linear_clamp, uv, 0.0).rgb;
}

fn lens_color(uv: vec2f) -> vec3f {
    if (params.chromatic <= 0.0) {
        return scene_tap(uv);
    }
    let centered = uv - vec2f(0.5);
    let offset = centered * dot(centered, centered) * params.chromatic;
    let red = scene_tap(uv - offset).r;
    let green = scene_tap(uv).g;
    let blue = scene_tap(uv + offset).b;
    return vec3f(red, green, blue);
}

fn white_balance(color: vec3f) -> vec3f {
    let to_lms = mat3x3f(
        0.390405, 0.0708416, 0.0231082,
        0.549941, 0.963172, 0.128021,
        0.00892632, 0.00135775, 0.936245,
    );
    let from_lms = mat3x3f(
        2.85847, -0.210182, -0.041812,
        -1.62879, 1.1582, -0.118169,
        -0.024891, 0.000324281, 1.06867,
    );
    return from_lms * ((to_lms * color) * params.white_balance.xyz);
}

fn grade(input: vec3f) -> vec3f {
    var color = white_balance(input);
    color = max(color * params.gain.xyz + params.lift.xyz, vec3f(0.0));
    color = 0.18 * pow(color / 0.18, params.power.xyz);
    let luma = luminance(color);
    return max(vec3f(luma) + (color - vec3f(luma)) * params.saturation, vec3f(0.0));
}

@fragment
fn finish(in: FullscreenOut) -> @location(0) vec4f {
    let hdr = lens_color(in.uv);
    var alpha = scene_alpha(in.uv);
    let glow = textureSampleLevel(bloom, linear_clamp, in.uv, 0.0).rgb;
    var color = mix(hdr, glow, params.bloom_strength) * params.exposure * auto_exposure();
    let centered = in.uv - vec2f(0.5);
    let vignette = clamp(1.0 - dot(centered, centered) * params.vignette, 0.0, 1.0);
    if (ALPHA_OUTPUT) {
        color *= mix(1.0, vignette, alpha);
    } else {
        color *= vignette;
    }
    if (params.graded == 1u) {
        color = grade(color);
    }
    if (params.curve == 0u) {
        color = agx(color);
    } else if (params.curve == 1u) {
        color = pbr_neutral(color);
    }
    var encoded = srgb_encode(clamp(color, vec3f(0.0), vec3f(1.0)));
    if (params.final_output == 0u) {
        return vec4f(encoded, 1.0);
    }
    let grained = apply_grain(encoded, in.position.xy, params.grain, params.grain_size);
    var noise = triangular_noise(vec2u(in.position.xy), u32(frame.time.z)) * params.dither / 255.0;
    if (ALPHA_OUTPUT) {
        let lit = clamp(max(alpha, max(encoded.r, max(encoded.g, encoded.b))) * 64.0, 0.0, 1.0);
        encoded = mix(encoded, grained, lit);
        noise *= lit;
    } else {
        encoded = grained;
    }
    encoded += vec3f(noise);
    if (ALPHA_OUTPUT) {
        encoded = max(encoded, vec3f(0.0));
        alpha = min(max(alpha, max(encoded.r, max(encoded.g, encoded.b))), 1.0);
        encoded = min(encoded, vec3f(alpha));
    }
    if (params.srgb_target == 1u) {
        return vec4f(srgb_decode(encoded), alpha);
    }
    return vec4f(encoded, alpha);
}
