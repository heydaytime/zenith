@group(1) @binding(0) var raw_ao: texture_2d<f32>;

fn denoise_along(pixel: vec2i, step: vec2i) -> vec4f {
    let size = vec2i(ao.half_size);
    let center = textureLoad(raw_ao, pixel, 0);
    var sum = 0.0;
    var total = 0.0;
    for (var i = -2; i <= 2; i++) {
        let tap = textureLoad(raw_ao, clamp(pixel + step * i, vec2i(0), size - 1), 0);
        let tent = select(1.0, 0.5, abs(i) == 2);
        let reach = 1.0 + f32(abs(i));
        let similar = clamp(1.0 - abs(tap.y - center.y) / (center.y * 0.02 * reach), 0.0, 1.0);
        let weight = tent * similar;
        sum += tap.x * weight;
        total += weight;
    }
    return vec4f(sum / max(total, 1e-4), center.y, 0.0, 0.0);
}

@fragment
fn denoise_x(in: FullscreenOut) -> @location(0) vec4f {
    return denoise_along(vec2i(in.position.xy), vec2i(1, 0));
}

@fragment
fn denoise_y(in: FullscreenOut) -> @location(0) vec4f {
    return denoise_along(vec2i(in.position.xy), vec2i(0, 1));
}
