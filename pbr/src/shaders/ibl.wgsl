struct BakeParams {
    face_size: u32,
    mip: u32,
    samples: u32,
    source_size: u32,
    roughness: f32,
    source_mips: f32,
    pad0: f32,
    pad1: f32,
}

fn cube_direction(face: u32, uv: vec2f) -> vec3f {
    let s = uv.x * 2.0 - 1.0;
    let t = uv.y * 2.0 - 1.0;
    switch (face) {
        case 0u: { return normalize(vec3f(1.0, -t, -s)); }
        case 1u: { return normalize(vec3f(-1.0, -t, s)); }
        case 2u: { return normalize(vec3f(s, 1.0, t)); }
        case 3u: { return normalize(vec3f(s, -1.0, -t)); }
        case 4u: { return normalize(vec3f(s, -t, 1.0)); }
        default: { return normalize(vec3f(-s, -t, -1.0)); }
    }
}

fn hammersley(index: u32, count: u32) -> vec2f {
    return vec2f((f32(index) + 0.5) / f32(count), f32(reverseBits(index)) * 2.3283064365386963e-10);
}

fn ggx_half_vector(xi: vec2f, alpha: f32) -> vec3f {
    let phi = TAU * xi.x;
    let cos_theta = sqrt((1.0 - xi.y) / (1.0 + (alpha * alpha - 1.0) * xi.y));
    let sin_theta = sqrt(max(1.0 - cos_theta * cos_theta, 0.0));
    return vec3f(sin_theta * cos(phi), sin_theta * sin(phi), cos_theta);
}

fn tangent_frame(n: vec3f) -> mat3x3f {
    let up = select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0), abs(n.z) < 0.999);
    let tangent = normalize(cross(up, n));
    return mat3x3f(tangent, cross(n, tangent), n);
}
