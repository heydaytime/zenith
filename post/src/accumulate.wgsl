@group(1) @binding(0) var source: texture_2d<f32>;
@group(1) @binding(1) var<uniform> share: vec4f;

@fragment
fn accumulate(in: FullscreenOut) -> @location(0) vec4f {
    let color = textureLoad(source, vec2i(in.position.xy), 0);
    return vec4f(min(color.rgb, vec3f(share.y)), color.a) * share.x;
}
