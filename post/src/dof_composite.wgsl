@group(1) @binding(0) var color: texture_2d<f32>;
@group(1) @binding(1) var depth: texture_depth_2d;
@group(1) @binding(2) var far_blur: texture_2d<f32>;
@group(1) @binding(3) var near_blur: texture_2d<f32>;

@fragment
fn composite(in: FullscreenOut) -> @location(0) vec4f {
    let sharp = textureLoad(color, vec2i(in.position.xy), 0).rgb;
    let coc = coc_radius(textureLoad(depth, depth_texel(in.uv), 0));
    let far = textureSampleLevel(far_blur, linear_clamp, in.uv, 0.0);
    let near = textureSampleLevel(near_blur, linear_clamp, in.uv, 0.0);
    let far_color = far.rgb / max(far.a, 1e-4);
    let far_mix = smoothstep(1.0, 3.0, coc) * clamp(far.a * 8.0, 0.0, 1.0);
    let focused = mix(sharp, far_color, far_mix);
    let alpha = clamp(near.a, 0.0, 1.0);
    return vec4f(focused * (1.0 - alpha) + near.rgb, 1.0);
}
