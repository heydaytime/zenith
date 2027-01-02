const TRACED: bool = false;

fn chance(pixel: vec2f, salt: u32) -> f32 {
    return 0.0;
}

fn sun_open(world: vec3f, geometric: vec3f, facet: vec3f, n_dot_l: f32, view_depth: f32, pixel: vec2f) -> f32 {
    return sun_visibility(world, geometric, n_dot_l, view_depth, pixel);
}

fn lamp_open(index: u32, world: vec3f, facet: vec3f, pixel: vec2f) -> f32 {
    return 1.0;
}

fn point_open(index: u32, world: vec3f, facet: vec3f, pixel: vec2f) -> f32 {
    return 1.0;
}

fn surroundings(shaded: Shaded, n: vec3f, geometric: vec3f, facet: vec3f, v: vec3f, world: vec3f, pixel: vec2f, occlusion: f32) -> vec3f {
    return image_lighting(shaded, n, geometric, v, occlusion * ambient_occlusion(pixel));
}
