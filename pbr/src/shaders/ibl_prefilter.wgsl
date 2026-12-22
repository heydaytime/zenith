@group(1) @binding(0) var source: texture_cube<f32>;
@group(1) @binding(1) var destination: texture_storage_2d_array<rgba16float, write>;
@group(1) @binding(2) var<uniform> params: BakeParams;

fn distribution(n_dot_h: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let f = (n_dot_h * a2 - n_dot_h) * n_dot_h + 1.0;
    return a2 / (PI * f * f);
}

@compute @workgroup_size(8, 8, 1)
fn prefilter(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= params.face_size || id.y >= params.face_size) {
        return;
    }
    let n = cube_direction(id.z, (vec2f(id.xy) + 0.5) / f32(params.face_size));
    let alpha = max(params.roughness * params.roughness, 1e-3);
    let basis = tangent_frame(n);
    let source_texel = 4.0 * PI / (6.0 * f32(params.source_size * params.source_size));
    var sum = vec3f(0.0);
    var weight = 0.0;
    for (var index = 0u; index < params.samples; index++) {
        let h = basis * ggx_half_vector(hammersley(index, params.samples), alpha);
        let n_dot_h = dot(n, h);
        let l = 2.0 * n_dot_h * h - n;
        let n_dot_l = dot(n, l);
        if (n_dot_l > 0.0) {
            let pdf = distribution(n_dot_h, alpha) * 0.25;
            let sample_angle = 1.0 / (f32(params.samples) * pdf + 1e-6);
            let lod = clamp(0.5 * log2(sample_angle / source_texel) + 1.0, 0.0, params.source_mips - 1.0);
            sum += textureSampleLevel(source, linear_clamp, l, lod).rgb * n_dot_l;
            weight += n_dot_l;
        }
    }
    textureStore(destination, id.xy, id.z, vec4f(sum / max(weight, 1e-6), 1.0));
}
