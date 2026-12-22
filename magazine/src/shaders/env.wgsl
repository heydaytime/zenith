const ANALYTIC_BOXES: u32 = 3u;

struct Softbox {
    center: vec4f,
    right: vec4f,
    up: vec4f,
    color: vec4f,
}

struct Studio {
    boxes: array<Softbox, 4>,
    ambient: vec4f,
}

@group(0) @binding(0) var<uniform> params: BakeParams;
@group(0) @binding(1) var<uniform> studio: Studio;
@group(0) @binding(2) var destination: texture_storage_2d_array<rgba16float, write>;

fn softbox(light: Softbox, direction: vec3f) -> vec3f {
    let facing = dot(direction, light.center.xyz);
    if (facing <= 0.0) {
        return vec3f(0.0);
    }
    let p = direction / facing - light.center.xyz;
    let x = abs(dot(p, light.right.xyz)) / light.right.w;
    let y = abs(dot(p, light.up.xyz)) / light.up.w;
    let soft = light.color.w;
    let mask = (1.0 - smoothstep(1.0 - soft, 1.0, x)) * (1.0 - smoothstep(1.0 - soft, 1.0, y));
    let falloff = 1.0 - 0.35 * (x * x + y * y) * 0.5;
    return light.color.rgb * light.center.w * mask * falloff;
}

fn radiance(direction: vec3f, first_box: u32) -> vec3f {
    let height = direction.y;
    let sky = mix(studio.ambient.rgb * 0.35, studio.ambient.rgb, smoothstep(-0.2, 0.8, height));
    var total = sky * mix(0.25, 1.0, smoothstep(-0.05, 0.05, height));
    for (var index = first_box; index < 4u; index++) {
        total += softbox(studio.boxes[index], direction);
    }
    return total;
}

fn texel_direction(id: vec3u) -> vec3f {
    let uv = (vec2f(id.xy) + 0.5) / f32(params.face_size);
    return cube_direction(id.z, uv);
}

@compute @workgroup_size(8, 8, 1)
fn bake_specular(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= params.face_size || id.y >= params.face_size) {
        return;
    }
    let normal = texel_direction(id);
    if (params.roughness <= 0.0) {
        textureStore(destination, id.xy, id.z, vec4f(radiance(normal, 0u), 1.0));
        return;
    }
    let frame = tangent_frame(normal);
    let alpha = params.roughness * params.roughness;
    var total = vec3f(0.0);
    var weight = 0.0;
    for (var index = 0u; index < params.samples; index++) {
        let half_vector = frame * ggx_half_vector(hammersley(index, params.samples), alpha);
        let light = reflect(-normal, half_vector);
        let n_dot_l = dot(normal, light);
        if (n_dot_l > 0.0) {
            total += radiance(light, 0u) * n_dot_l;
            weight += n_dot_l;
        }
    }
    textureStore(destination, id.xy, id.z, vec4f(total / max(weight, 1e-4), 1.0));
}

@compute @workgroup_size(8, 8, 1)
fn bake_irradiance(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= params.face_size || id.y >= params.face_size) {
        return;
    }
    let normal = texel_direction(id);
    let frame = tangent_frame(normal);
    var total = vec3f(0.0);
    for (var index = 0u; index < params.samples; index++) {
        let xi = hammersley(index, params.samples);
        let radius = sqrt(xi.y);
        let phi = TAU * xi.x;
        let local = vec3f(radius * cos(phi), radius * sin(phi), sqrt(max(1.0 - xi.y, 0.0)));
        total += radiance(frame * local, ANALYTIC_BOXES);
    }
    textureStore(destination, id.xy, id.z, vec4f(total / f32(params.samples), 1.0));
}
