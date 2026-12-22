@group(1) @binding(2) var trail_previous: texture_2d<f32>;

@fragment
fn fx_resolve_trail_fs(in: FxResolveOut) -> @location(0) vec4f {
    let previous = textureLoad(trail_previous, vec2i(in.position.xy), 0).rgb;
    return vec4f(previous * splat.decay[fx_level(in)] + fx_drain(in), 0.0);
}
