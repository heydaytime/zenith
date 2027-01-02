const TRACED: bool = false;

fn chance(pixel: vec2f, salt: u32) -> f32 {
    return 0.0;
}

fn sun_open(world: vec3f, geometric: vec3f, facet: vec3f, n_dot_l: f32, view_depth: f32, pixel: vec2f) -> f32 {
    return sun_visibility(world, geometric, n_dot_l, view_depth, pixel);
}

fn lamp_aim(index: u32, world: vec3f, pixel: vec2f, salt: u32) -> vec4f {
    return vec4f(lamps[index].center, 1.0);
}

fn lamp_open(index: u32, world: vec3f, facet: vec3f, seen: vec3f, pixel: vec2f) -> f32 {
    return 1.0;
}

fn point_open(index: u32, world: vec3f, facet: vec3f, pixel: vec2f) -> f32 {
    return 1.0;
}

fn beyond_glass(material: u32, world: vec3f, n: vec3f, facet: vec3f, v: vec3f, alpha: f32, pixel: vec2f) -> vec3f {
    let glass = materials[material];
    let way = select(-v, refract(-v, n, 1.0 / glass.ior), glass.thickness > 0.0);
    let lod = shading.environment.w * sqrt(alpha);
    let sky = textureSampleLevel(specular_cube, linear_clamp, rotate_environment(way, shading.rotation), lod).rgb;
    return sky * shading.environment.y * exp(-glass.absorption * glass.thickness);
}

fn surroundings(shaded: Shaded, n: vec3f, geometric: vec3f, facet: vec3f, v: vec3f, world: vec3f, pixel: vec2f, occlusion: f32) -> vec3f {
    return image_lighting(shaded, n, geometric, v, occlusion * ambient_occlusion(pixel));
}
