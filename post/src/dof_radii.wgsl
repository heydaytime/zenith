@group(1) @binding(4) var coc: texture_2d<f32>;
@group(1) @binding(5) var tiles: texture_2d<f32>;

fn blur_radii(pixel: vec2i) -> vec2f {
    let far = textureLoad(coc, pixel, 0).x * 0.5;
    let tile_count = vec2i(textureDimensions(tiles, 0));
    let tile = pixel / DOF_TILE;
    var near = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = clamp(tile + vec2i(x, y), vec2i(0), tile_count - vec2i(1));
            near = max(near, textureLoad(tiles, at, 0).x);
        }
    }
    return vec2f(far, near * 0.5);
}

fn samples_for(radius: f32) -> u32 {
    return u32(clamp(ceil(radius), 1.0, 24.0));
}
