fn film_grain(pixel: vec2f, size: f32, seed: u32) -> f32 {
    let q = pixel / max(size, 1.0);
    let f = fract(q);
    let s = f * f * (3.0 - 2.0 * f);
    let cell = vec2u(floor(q));
    let salt = pcg(seed);
    let top = pcg(cell.y ^ salt);
    let bottom = pcg((cell.y + 1u) ^ salt);
    let n00 = triangular_unit(pcg(cell.x ^ top));
    let n10 = triangular_unit(pcg((cell.x + 1u) ^ top));
    let n01 = triangular_unit(pcg(cell.x ^ bottom));
    let n11 = triangular_unit(pcg((cell.x + 1u) ^ bottom));
    let value = mix(mix(n00, n10, s.x), mix(n01, n11, s.x), s.y);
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
