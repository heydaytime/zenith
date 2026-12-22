struct FxSplat {
    levels: array<vec4u, 4>,
    decay: vec4f,
    gain: vec4f,
    info: vec4u,
    scale: vec4f,
}

fn fx_level_index(level: u32, pixel: vec2u) -> u32 {
    let span = splat.levels[level];
    let quad = pixel >> vec2u(1u);
    let lane = (pixel.y & 1u) * 2u + (pixel.x & 1u);
    return span.w + ((quad.y * span.z + quad.x) * 4u + lane) * 3u;
}
