@group(1) @binding(0) var tile_source: texture_2d<f32>;

fn tile_tap(pixel: vec2i) -> vec2f {
    let size = vec2i(textureDimensions(tile_source, 0));
    return textureLoad(tile_source, min(pixel, size - vec2i(1)), 0).xy;
}

@fragment
fn tiles_coarse(in: FullscreenOut) -> @location(0) vec4f {
    let base = vec2i(in.position.xy) * 4;
    var near = 0.0;
    var far = 0.0;
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let coc = tile_tap(base + vec2i(x, y));
            far = max(far, coc.x);
            near = max(near, -coc.y);
        }
    }
    return vec4f(near, far, 0.0, 0.0);
}

@fragment
fn tiles(in: FullscreenOut) -> @location(0) vec4f {
    let base = vec2i(in.position.xy) * 4;
    var widest = vec2f(0.0);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            widest = max(widest, tile_tap(base + vec2i(x, y)));
        }
    }
    return vec4f(widest, 0.0, 0.0);
}
