@group(1) @binding(0) var half_ao: texture_2d<f32>;
@group(1) @binding(1) var depth_source: texture_depth_2d;
@group(1) @binding(2) var color_source: texture_2d<f32>;

@fragment
fn composite(in: FullscreenOut) -> @location(0) vec4f {
    let pixel = vec2i(in.position.xy);
    let color = textureLoad(color_source, pixel, 0);
    let depth = textureLoad(depth_source, pixel, 0);
    if (depth <= 0.0) {
        return color;
    }
    return vec4f(color.rgb * ambient_visibility(half_ao, vec4f(in.position.xy, depth, 1.0)), color.a);
}
