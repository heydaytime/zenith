@group(1) @binding(0) var far_vertical: texture_2d<f32>;
@group(1) @binding(1) var far_both: texture_2d<f32>;
@group(1) @binding(2) var near_vertical: texture_2d<f32>;
@group(1) @binding(3) var near_both: texture_2d<f32>;

struct Blur {
    @location(0) far: vec4f,
    @location(1) near: vec4f,
}

@fragment
fn hex_second(in: FullscreenOut) -> Blur {
    let texel = 1.0 / vec2f(textureDimensions(far_vertical, 0));
    let radii = blur_radii(vec2i(in.position.xy));
    var out: Blur;
    if (radii.x < 0.5) {
        let a = textureSampleLevel(far_vertical, linear_clamp, in.uv, 0.0);
        let b = textureSampleLevel(far_both, linear_clamp, in.uv, 0.0);
        out.far = (a + b) / 3.0;
    } else {
        let count = samples_for(radii.x);
        let a = sweep(far_vertical, in.uv, aperture_axis(1.0) * radii.x * texel, count);
        let b = sweep(far_both, in.uv, aperture_axis(2.0) * radii.x * texel, count);
        out.far = (a + b) / 3.0;
    }
    if (radii.y >= 0.5) {
        let count = samples_for(radii.y);
        let a = sweep(near_vertical, in.uv, aperture_axis(1.0) * radii.y * texel, count);
        let b = sweep(near_both, in.uv, aperture_axis(2.0) * radii.y * texel, count);
        out.near = (a + b) / 3.0;
    }
    return out;
}
