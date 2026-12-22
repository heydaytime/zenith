@group(1) @binding(0) var far_layer: texture_2d<f32>;
@group(1) @binding(1) var near_layer: texture_2d<f32>;

struct Sweeps {
    @location(0) far_vertical: vec4f,
    @location(1) far_both: vec4f,
    @location(2) near_vertical: vec4f,
    @location(3) near_both: vec4f,
}

@fragment
fn hex_first(in: FullscreenOut) -> Sweeps {
    let texel = 1.0 / vec2f(textureDimensions(far_layer, 0));
    let radii = blur_radii(vec2i(in.position.xy));
    var out: Sweeps;
    if (radii.x < 0.5) {
        let center = textureSampleLevel(far_layer, linear_clamp, in.uv, 0.0);
        out.far_vertical = center;
        out.far_both = center * 2.0;
    } else {
        let count = samples_for(radii.x);
        let vertical = sweep(far_layer, in.uv, aperture_axis(0.0) * radii.x * texel, count);
        let diagonal = sweep(far_layer, in.uv, aperture_axis(1.0) * radii.x * texel, count);
        out.far_vertical = vertical;
        out.far_both = vertical + diagonal;
    }
    if (radii.y >= 0.5) {
        let count = samples_for(radii.y);
        let vertical = sweep(near_layer, in.uv, aperture_axis(0.0) * radii.y * texel, count);
        let diagonal = sweep(near_layer, in.uv, aperture_axis(1.0) * radii.y * texel, count);
        out.near_vertical = vertical;
        out.near_both = vertical + diagonal;
    }
    return out;
}
