@group(0) @binding(0) var source: texture_2d<f32>;

@fragment
fn fill(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let texel = clamp(vec2i(floor(position.xy)) - vec2i(PAGE_BORDER), vec2i(0), vec2i(PAGE_TILE - 1));
    return textureLoad(source, texel, 0);
}

@fragment
fn down(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let texel = vec2i(floor(position.xy)) * 2;
    let sum = textureLoad(source, texel, 0)
        + textureLoad(source, texel + vec2i(1, 0), 0)
        + textureLoad(source, texel + vec2i(0, 1), 0)
        + textureLoad(source, texel + vec2i(1, 1), 0);
    return sum * 0.25;
}
