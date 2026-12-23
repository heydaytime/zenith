@group(1) @binding(0) var depth_source: texture_depth_2d;

@fragment
fn far_depth(in: FullscreenOut) -> @location(0) vec4f {
    let pixel = pixel_of_block(vec2i(in.position.xy));
    return vec4f(ao_distance(textureLoad(depth_source, pixel, 0)), 0.0, 0.0, 1.0);
}
