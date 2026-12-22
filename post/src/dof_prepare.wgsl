@group(1) @binding(0) var color: texture_2d<f32>;
@group(1) @binding(1) var depth: texture_depth_2d;

struct Layers {
    @location(0) far: vec4f,
    @location(1) near: vec4f,
    @location(2) coc: vec2f,
}

@fragment
fn prepare(in: FullscreenOut) -> Layers {
    let base = vec2i(in.position.xy) * 2;
    let size = vec2i(params.full_size);
    var far = vec4f(0.0);
    var near = vec4f(0.0);
    var largest = -1e9;
    var smallest = 1e9;
    for (var i = 0; i < 4; i++) {
        let texel = min(base + vec2i(i & 1, i >> 1), size - vec2i(1));
        let c = textureLoad(color, texel, 0).rgb;
        let uv = (vec2f(texel) + 0.5) / params.full_size;
        let coc = coc_radius(textureLoad(depth, depth_texel(uv), 0));
        let w_far = clamp(coc - 1.0, 0.0, 1.0);
        let w_near = clamp(-coc - 1.0, 0.0, 1.0);
        far += vec4f(c, 1.0) * w_far;
        near += vec4f(c, 1.0) * w_near;
        largest = max(largest, coc);
        smallest = min(smallest, coc);
    }
    var out: Layers;
    out.far = far * 0.25;
    out.near = near * 0.25;
    out.coc = vec2f(largest, smallest);
    return out;
}
