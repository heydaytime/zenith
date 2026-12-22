const PI: f32 = 3.14159265358979;
const TAU: f32 = 6.28318530717959;

fn pcg(seed: u32) -> u32 {
    let state = seed * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn hash_unit(seed: u32) -> f32 {
    return f32(pcg(seed)) / 4294967295.0;
}

fn triangular_unit(hash: u32) -> f32 {
    return (f32(hash & 0xffffu) + f32(hash >> 16u)) / 65535.0 - 1.0;
}

fn triangular_noise(pixel: vec2u, frame_index: u32) -> f32 {
    return triangular_unit(pcg(pixel.x ^ pcg(pixel.y ^ pcg(frame_index))));
}
