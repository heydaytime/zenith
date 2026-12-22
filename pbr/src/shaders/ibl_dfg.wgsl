@group(1) @binding(0) var destination: texture_storage_2d<rgba16float, write>;
@group(1) @binding(1) var<uniform> params: BakeParams;

fn visibility(n_dot_v: f32, n_dot_l: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let lambda_v = n_dot_l * sqrt((n_dot_v - a2 * n_dot_v) * n_dot_v + a2);
    let lambda_l = n_dot_v * sqrt((n_dot_l - a2 * n_dot_l) * n_dot_l + a2);
    return 0.5 / max(lambda_v + lambda_l, 1e-7);
}

@compute @workgroup_size(8, 8, 1)
fn integrate(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= params.face_size || id.y >= params.face_size) {
        return;
    }
    let n_dot_v = (f32(id.x) + 0.5) / f32(params.face_size);
    let perceptual = (f32(id.y) + 0.5) / f32(params.face_size);
    let alpha = perceptual * perceptual;
    let v = vec3f(sqrt(1.0 - n_dot_v * n_dot_v), 0.0, n_dot_v);
    var response = vec2f(0.0);
    for (var index = 0u; index < params.samples; index++) {
        let h = ggx_half_vector(hammersley(index, params.samples), alpha);
        let v_dot_h = clamp(dot(v, h), 0.0, 1.0);
        let l = 2.0 * v_dot_h * h - v;
        let n_dot_l = clamp(l.z, 0.0, 1.0);
        let n_dot_h = clamp(h.z, 0.0, 1.0);
        if (n_dot_l > 0.0) {
            let g = visibility(n_dot_v, n_dot_l, alpha) * n_dot_l * v_dot_h / max(n_dot_h, 1e-6);
            let fresnel = pow(1.0 - v_dot_h, 5.0);
            response += vec2f(g * fresnel, g);
        }
    }
    let result = response * (4.0 / f32(params.samples));
    textureStore(destination, id.xy, vec4f(result, 0.0, 1.0));
}
