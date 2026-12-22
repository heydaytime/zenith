@group(1) @binding(1) var normal_source: texture_2d<f32>;

fn view_normal(pixel: vec2i, center: vec3f) -> vec3f {
    let world = textureLoad(normal_source, pixel, 0).xyz;
    let normal = normalize((frame.view * vec4f(world, 0.0)).xyz);
    return select(normal, -normal, dot(normal, center) > 0.0);
}
