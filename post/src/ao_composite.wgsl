@group(1) @binding(0) var color_source: texture_2d<f32>;
@group(1) @binding(1) var occlusion: texture_2d<f32>;

@fragment
fn composite(in: FullscreenOut) -> @location(0) vec4f {
    let pixel = vec2i(in.position.xy);
    let color = textureLoad(color_source, pixel, 0);
    return vec4f(color.rgb * textureLoad(occlusion, pixel, 0).r, color.a);
}
