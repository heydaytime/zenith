@group(1) @binding(0) var half_ao: texture_2d<f32>;
@group(1) @binding(1) var depth_source: texture_depth_2d;

@fragment
fn upsample(in: FullscreenOut) -> @location(0) vec4f {
    let depth = textureLoad(depth_source, vec2i(in.position.xy), 0);
    if (depth <= 0.0) {
        return vec4f(1.0);
    }
    return vec4f(ambient_visibility(half_ao, vec4f(in.position.xy, depth, 1.0)));
}
