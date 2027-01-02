@group(2) @binding(0) var base_color_map: texture_2d<f32>;
@group(2) @binding(1) var metallic_roughness_map: texture_2d<f32>;
@group(2) @binding(2) var normal_map: texture_2d<f32>;
@group(2) @binding(3) var occlusion_map: texture_2d<f32>;
@group(2) @binding(4) var emissive_map: texture_2d<f32>;
@group(2) @binding(5) var material_sampler: sampler;

struct Surface {
    base_color: vec4f,
    normal: vec3f,
    geometric_normal: vec3f,
    metallic: f32,
    perceptual_roughness: f32,
    occlusion: f32,
    emissive: vec3f,
    alpha_cutoff: f32,
    coat: f32,
    coat_roughness: f32,
    coat_ior: f32,
    coat_darkening: f32,
    reflectance: f32,
    transmission: f32,
}

fn dither_cutoff(pixel: vec2f, index: u32) -> f32 {
    let shifted = pixel + 5.588238 * f32(index % 61u);
    let noise = fract(52.9829189 * fract(dot(shifted, vec2f(0.06711056, 0.00583715))));
    return clamp(fract(noise + 0.61803399 * (frame.time.z % 1024.0)), 0.002, 0.998);
}

fn coverage_cutoff(cutoff: f32, flags: u32, pixel: vec2f, index: u32) -> f32 {
    if ((flags & FLAG_DITHERED) != 0u) {
        return dither_cutoff(pixel, index);
    }
    return cutoff;
}

fn unpack_srgb(packed: u32) -> vec4f {
    let raw = unpack4x8unorm(packed);
    return vec4f(srgb_decode(raw.rgb), raw.a);
}

fn material_coverage(uv: vec2f, index: u32, opacity: f32, pixel: vec2f) -> f32 {
    let instance = instances[index];
    let material = materials[instance_material(instance)];
    let sharper = log2(texture_footprint());
    let texel = textureSampleBias(base_color_map, material_sampler, uv, sharper);
    let alpha = texel.a * material.base_color.a * unpack_srgb(instance.base_color).a * opacity;
    return alpha - coverage_cutoff(material.alpha_cutoff, material.flags, pixel, index);
}

fn program_row(index: u32, row: u32) -> vec4f {
    return program_rows[materials[instance_material(instances[index])].program_row + row];
}

fn rest_position(in: MeshOut) -> vec3f {
    if (abs(in.tangent.w) < 1.5) {
        return in.local;
    }
    let model = instance_model(instances[in.instance]);
    let x = cross(model[1].xyz, model[2].xyz);
    let y = cross(model[2].xyz, model[0].xyz);
    let z = cross(model[0].xyz, model[1].xyz);
    return vec3f(dot(x, in.tangent.xyz), dot(y, in.tangent.xyz), dot(z, in.tangent.xyz)) / dot(model[0].xyz, x);
}

fn material_surface(in: MeshOut, front: bool) -> Surface {
    let instance = instances[in.instance];
    let material = materials[instance_material(instance)];
    let sharper = log2(texture_footprint());
    let base_texel = textureSampleBias(base_color_map, material_sampler, in.uv, sharper);
    let mr_texel = textureSampleBias(metallic_roughness_map, material_sampler, in.uv, sharper);
    let normal_texel = textureSampleBias(normal_map, material_sampler, in.uv, sharper).xyz;
    let occlusion_texel = textureSampleBias(occlusion_map, material_sampler, in.uv, sharper).r;
    let emissive_texel = textureSampleBias(emissive_map, material_sampler, in.uv, sharper).rgb;
    let tint = unpack_srgb(instance.base_color);
    let instance_surface = unpack4x8unorm(instance.surface);
    let instance_glow = unpack_srgb(instance.emissive).rgb * unpack2x16float(instance.surface).y;
    var toward_eye = front != MIRRORED;
    if (BY_NORMALS) {
        let facet = cross(dpdx(in.world), dpdy(in.world));
        toward_eye = dot(facet, frame.position.xyz - in.world) * dot(facet, in.normal) >= 0.0;
    }
    let facing = select(-1.0, 1.0, toward_eye);
    let geometric = normalize(in.normal) * facing;
    var normal = geometric;
    if ((material.flags & FLAG_NORMAL_MAP) != 0u) {
        let tangent = normalize(in.tangent.xyz - geometric * dot(geometric, in.tangent.xyz));
        let bitangent = cross(geometric, tangent) * in.tangent.w * facing;
        let local = (normal_texel * 2.0 - 1.0) * vec3f(material.normal_scale, material.normal_scale, 1.0);
        normal = normalize(mat3x3f(tangent, bitangent, geometric) * local);
    }
    var surface: Surface;
    surface.base_color = base_texel * material.base_color * tint;
    if ((material.flags & FLAG_PLAIN_VERTICES) == 0u) {
        surface.base_color *= in.color;
    }
    surface.normal = normal;
    surface.geometric_normal = geometric;
    surface.metallic = clamp(mr_texel.b * material.metallic * instance_surface.x, 0.0, 1.0);
    surface.perceptual_roughness = clamp(mr_texel.g * material.roughness * instance_surface.y, 0.03, 1.0);
    surface.occlusion = 1.0 + material.occlusion_strength * (occlusion_texel - 1.0);
    surface.emissive = emissive_texel * material.emissive * material.emissive_strength + instance_glow;
    surface.alpha_cutoff = coverage_cutoff(material.alpha_cutoff, material.flags, in.clip.xy, in.instance);
    surface.transmission = material.transmission;
    surface.coat = material.coat;
    if ((material.flags & FLAG_COAT_MAP) != 0u) {
        surface.coat *= mr_texel.r;
    }
    surface.coat_ior = material.coat_ior;
    surface.coat_darkening = material.coat_darkening;
    surface.coat_roughness = clamp(material.coat_roughness, 0.03, 1.0);
    surface.reflectance = material.reflectance;
    return program_surface(in, surface);
}
