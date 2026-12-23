@group(1) @binding(1) var normal_source: texture_2d<f32>;

const LEAST_FACING: f32 = 0.05;

fn view_normal(pixel: vec2i, center: vec3f) -> vec3f {
    let normal = normalize(textureLoad(normal_source, pixel, 0).xyz);
    let toward_eye = normalize(-center);
    return normalize(normal + toward_eye * max(LEAST_FACING - dot(normal, toward_eye), 0.0));
}
