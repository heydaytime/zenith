@group(1) @binding(5) var grain_lattice: texture_2d<f32>;

fn film_grain(pixel: vec2f, size: f32, seed: u32) -> f32 {
    let q = pixel / max(size, 1.0);
    let f = fract(q);
    let s = f * f * (3.0 - 2.0 * f);
    let side = textureDimensions(grain_lattice);
    let salt = pcg(seed);
    let start = vec2f(vec2u(salt, salt >> 16u) % side) + 0.5;
    let value = textureSampleLevel(grain_lattice, linear_repeat, (floor(q) + s + start) / vec2f(side), 0.0).r;
    let contrast = mix(1.0, 1.6, clamp(size - 1.0, 0.0, 1.0));
    return value * contrast;
}

fn grain_response(encoded_luma: f32) -> f32 {
    let l = clamp(encoded_luma, 0.0, 1.0);
    return mix(0.35, 1.0, 1.0 - (2.0 * l - 1.0) * (2.0 * l - 1.0));
}

fn apply_grain(encoded: vec3f, pixel: vec2f, intensity: f32, size: f32) -> vec3f {
    if (intensity <= 0.0) {
        return encoded;
    }
    let seed = u32(frame.time.z);
    let response = grain_response(luminance(encoded));
    return encoded + vec3f(film_grain(pixel, size, seed) * intensity * response);
}
