@group(3) @binding(0) var<uniform> shading: Shading;
@group(3) @binding(1) var<storage, read> lights: array<Light>;
@group(3) @binding(2) var<storage, read> cluster_masks: array<u32>;
@group(3) @binding(3) var shadow_map: texture_depth_2d_array;
@group(3) @binding(4) var shadow_sampler: sampler_comparison;
@group(3) @binding(5) var specular_cube: texture_cube<f32>;
@group(3) @binding(6) var radiance_cube: texture_cube<f32>;
@group(3) @binding(7) var dfg_lut: texture_2d<f32>;
@group(3) @binding(8) var<storage, read> sh: array<vec4f, 9>;
@group(3) @binding(9) var screen_occlusion: texture_2d<f32>;

const SHADOW_TAPS: u32 = 12u;
const GOLDEN_ANGLE: f32 = 2.39996323;

fn interleaved_gradient_noise(pixel: vec2f, frame_index: f32) -> f32 {
    let shifted = pixel + 5.588238 * (frame_index % 64.0);
    return fract(52.9829189 * fract(dot(shifted, vec2f(0.06711056, 0.00583715))));
}

fn cascade_visibility(index: u32, world: vec3f, spin: f32) -> f32 {
    let clip = shading.cascades[index] * vec4f(world, 1.0);
    let uv = vec2f(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5);
    let radius = shading.shadow.z / (shading.texels[index] * shading.shadow.x);
    let reach = max(radius, 1.5 * shading.shadow.y);
    var lit = 0.0;
    for (var tap = 0u; tap < SHADOW_TAPS; tap++) {
        let distance = sqrt((f32(tap) + 0.5) / f32(SHADOW_TAPS));
        let angle = f32(tap) * GOLDEN_ANGLE + spin;
        let offset = vec2f(cos(angle), sin(angle)) * distance * reach;
        lit += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + offset, index, clip.z);
    }
    return lit / f32(SHADOW_TAPS);
}

fn sun_visibility(world: vec3f, geometric: vec3f, n_dot_l: f32, view_depth: f32, pixel: vec2f) -> f32 {
    if (view_depth >= shading.splits.w || shading.sun_direction.w < 0.5) {
        return 1.0;
    }
    var index = 3u;
    for (var i = 2i; i >= 0; i--) {
        if (view_depth < shading.splits[i]) {
            index = u32(i);
        }
    }
    let noise = interleaved_gradient_noise(pixel, frame.time.z);
    let far = shading.splits[index];
    let near = select(shading.splits[max(index, 1u) - 1u], 0.0, index == 0u);
    let band = (far - near) * shading.shadow.w;
    let blend = clamp((view_depth - (far - band)) / band, 0.0, 1.0);
    if (blend > fract(noise * 7.31 + 0.5)) {
        if (index == 3u) {
            return 1.0;
        }
        index += 1u;
    }
    let slope = clamp(1.0 - n_dot_l, 0.0, 1.0);
    let offset = geometric * (0.6 + 1.6 * slope);
    let visibility = cascade_visibility(index, world + offset * shading.texels[index], noise * TAU);
    return visibility;
}

fn point_lighting(shaded: Shaded, n: vec3f, v: vec3f, world: vec3f, facet: vec3f, pixel: vec2f, view_depth: f32) -> vec3f {
    let grid = shading.grid;
    let tile = vec2u(pixel * vec2f(grid.xy) * frame.viewport.zw);
    let slice = cluster_slice(view_depth, shading.cluster_depth, grid.z);
    let cluster = min(tile.x, grid.x - 1u) + grid.x * (min(tile.y, grid.y - 1u) + grid.y * slice);
    let used = (shading.counts.x + 31u) / 32u;
    var color = vec3f(0.0);
    var weights = 0.0;
    var picked = 0u;
    var seen = 0u;
    let dice = chance(pixel, 5u);
    for (var word = 0u; word < used; word++) {
        var bits = cluster_masks[cluster * grid.w + word];
        while (bits != 0u) {
            let bit = firstTrailingBit(bits);
            bits &= bits - 1u;
            let light = lights[word * 32u + bit];
            let to_light = light.position - world;
            let distance_squared = max(dot(to_light, to_light), 1e-6);
            let ratio = distance_squared / (light.radius * light.radius);
            if (ratio >= 1.0 || dot(to_light, n) <= 0.0) {
                continue;
            }
            let window = 1.0 - ratio * ratio;
            let attenuation = window * window / max(distance_squared, 1e-4);
            let inverse_distance = inverseSqrt(distance_squared);
            let l = to_light * inverse_distance;
            let alpha = min(shaded.alpha + 0.5 * light.source_radius * inverse_distance, 1.0);
            let added = point_light(shaded, n, v, l, alpha) * light.color * attenuation;
            color += added;
            if (TRACED) {
                let weight = luminance(added);
                weights += weight;
                if (weight > 0.0 && fract(dice + 0.618034 * f32(seen)) * weights <= weight) {
                    picked = word * 32u + bit;
                }
                seen += 1u;
            }
        }
    }
    if (TRACED && weights > 0.0) {
        color *= point_open(picked, world, facet, pixel);
    }
    return color;
}

fn sh_irradiance(n: vec3f) -> vec3f {
    let c = n;
    var result = sh[0].rgb * 0.282095;
    result += sh[1].rgb * (0.488603 * c.y);
    result += sh[2].rgb * (0.488603 * c.z);
    result += sh[3].rgb * (0.488603 * c.x);
    result += sh[4].rgb * (1.092548 * c.x * c.y);
    result += sh[5].rgb * (1.092548 * c.y * c.z);
    result += sh[6].rgb * (0.315392 * (3.0 * c.z * c.z - 1.0));
    result += sh[7].rgb * (1.092548 * c.x * c.z);
    result += sh[8].rgb * (0.546274 * (c.x * c.x - c.y * c.y));
    return max(result, vec3f(0.0));
}

fn image_lighting(shaded: Shaded, n: vec3f, geometric: vec3f, v: vec3f, occlusion: f32) -> vec3f {
    let reflected = reflect(-v, n);
    let dominant = normalize(mix(reflected, n, shaded.alpha * shaded.alpha));
    let lod = shading.environment.w * shaded.perceptual_roughness;
    let prefiltered = textureSampleLevel(specular_cube, linear_clamp, rotate_environment(dominant, shading.rotation), lod).rgb;
    let response = mix(shaded.dfg.xxx, shaded.dfg.yyy, shaded.f0);
    let irradiance = sh_irradiance(rotate_environment(n, shading.rotation));
    let specular_occlusion = clamp(pow(shaded.n_dot_v + occlusion, exp2(-16.0 * shaded.alpha - 1.0)) - 1.0 + occlusion, 0.0, 1.0);
    let horizon = min(1.0 + dot(reflected, geometric), 1.0);
    let diffuse = irradiance * shaded.diffuse_color * (vec3f(1.0) - response) * occlusion;
    let specular = prefiltered * response * shaded.energy_compensation * specular_occlusion * horizon * horizon;
    let base = diffuse * shading.environment.x + specular * shading.environment.y;
    if (!COATED || shaded.coat <= 0.0) {
        return base;
    }
    let coat_roughness = sqrt(shaded.coat_alpha);
    let coat_n_dot_v = max(dot(shaded.coat_normal, v), 1e-4);
    let coat_dfg = textureSampleLevel(dfg_lut, linear_clamp, vec2f(coat_n_dot_v, coat_roughness), 0.0).xy;
    let coat = mix(coat_dfg.x, coat_dfg.y, shaded.coat_f0) * shaded.coat;
    let mirrored = rotate_environment(reflect(-v, shaded.coat_normal), shading.rotation);
    let sheen = textureSampleLevel(specular_cube, linear_clamp, mirrored, shading.environment.w * coat_roughness).rgb;
    return base * (1.0 - coat) + sheen * coat * shading.environment.y * occlusion;
}

fn fog_amount(direction: vec3f, distance: f32) -> f32 {
    let density = shading.fog_color.w;
    let falloff = shading.fog_params.x;
    let travelled = max(distance - shading.fog_params.w, 0.0);
    let base = density * exp(-falloff * (frame.position.y - shading.fog_params.y));
    let rate = falloff * direction.y;
    var depth = base * travelled;
    if (abs(rate) > 1e-4) {
        depth = base * (1.0 - exp(-clamp(rate * travelled, -40.0, 40.0))) / rate;
    }
    return min(1.0 - exp(-max(depth, 0.0)), shading.fog_params.z);
}

fn fog_color(direction: vec3f) -> vec3f {
    let toward_sun = clamp(dot(direction, shading.sun_direction.xyz), 0.0, 1.0);
    let glow = pow(toward_sun, shading.atmosphere.y) + 0.12 * toward_sun * toward_sun;
    return shading.fog_color.rgb + shading.sun_color.rgb * glow * shading.atmosphere.x * 0.1;
}

fn ambient_occlusion(pixel: vec2f) -> f32 {
    let size = vec2i(textureDimensions(screen_occlusion));
    return textureLoad(screen_occlusion, min(vec2i(pixel), size - 1), 0).r;
}

fn toward(n: vec3f, facet: vec3f, v: vec3f) -> vec3f {
    let least = 0.5 * dot(facet, v);
    return normalize(n + v * max(least - dot(n, v), 0.0));
}

fn shade_surface(in: MeshOut, surface: Surface, alpha: f32, flat_normal: vec3f) -> vec3f {
    let to_eye = frame.position.xyz - in.world;
    let distance = length(to_eye);
    let v = to_eye / distance;
    let facet = flat_normal * select(-1.0, 1.0, dot(flat_normal, v) > 0.0);
    var n = surface.normal;
    var coat_normal = surface.geometric_normal;
    if (TRACED) {
        n = toward(n, facet, v);
        coat_normal = toward(coat_normal, facet, v);
    }
    var shaded: Shaded;
    shaded.diffuse_color = surface.base_color.rgb * (1.0 - surface.metallic);
    var dielectric = surface.reflectance;
    var clear = 0.0;
    let glass = instance_material(instances[in.instance]);
    if (GLASS && surface.transmission > 0.0) {
        clear = surface.transmission * (1.0 - surface.metallic);
        shaded.diffuse_color *= 1.0 - surface.transmission;
        dielectric = fresnel_of(1.0, materials[glass].ior);
        if (materials[glass].thickness <= 0.0) {
            dielectric = 2.0 * dielectric / (1.0 + dielectric);
        }
    }
    shaded.f0 = mix(vec3f(dielectric), surface.base_color.rgb, surface.metallic);
    if (COATED && surface.coat > 0.0) {
        let bare = (surface.coat_ior - 1.0) / (surface.coat_ior + 1.0);
        shaded.coat_f0 = bare * bare;
        let amount = surface.coat * surface.coat_darkening;
        if (amount > 0.0) {
            let seen = f_schlick_scalar(shaded.coat_f0, 1.0, max(dot(n, v), 0.0));
            let spread = mix(1.0, surface.perceptual_roughness, surface.metallic);
            let kept = mix(vec3f(1.0), coat_absorption(surface.base_color.rgb, spread, seen, surface.coat_ior), amount);
            shaded.diffuse_color *= kept;
            shaded.f0 *= kept;
        }
    }
    shaded.f90 = clamp(dot(shaded.f0, vec3f(50.0 * 0.33)), 0.0, 1.0);
    shaded.alpha = alpha;
    shaded.perceptual_roughness = sqrt(alpha);
    shaded.n_dot_v = max(dot(n, v), 1e-4);
    shaded.dfg = textureSampleLevel(dfg_lut, linear_clamp, vec2f(shaded.n_dot_v, shaded.perceptual_roughness), 0.0).xy;
    shaded.energy_compensation = vec3f(1.0) + shaded.f0 * (1.0 / max(shaded.dfg.y, 1e-3) - 1.0);
    let returned = min(mix(shaded.dfg.xxx, shaded.dfg.yyy, shaded.f0) * shaded.energy_compensation, vec3f(1.0));
    if (LAYER == 1u) {
        return pane_tint(glass, surface.base_color.rgb) * (vec3f(1.0) - returned) * clear;
    }
    shaded.lit_color = shaded.diffuse_color;
    if (TRACED) {
        shaded.lit_color *= vec3f(1.0) - mix(shaded.dfg.xxx, shaded.dfg.yyy, shaded.f0);
    }
    shaded.coat = surface.coat;
    shaded.coat_normal = coat_normal;
    shaded.coat_alpha = max(surface.coat_roughness * surface.coat_roughness, MIN_ALPHA);
    let view_depth = frame.position.w / max(in.clip.z, 1e-9);
    let l = shading.sun_direction.xyz;
    let geometric_n_dot_l = dot(surface.geometric_normal, l);
    var color = vec3f(0.0);
    if (geometric_n_dot_l > -0.2) {
        let direct = direct_light(shaded, n, v, l, alpha) * shading.sun_color.rgb;
        if (!TRACED || any(direct > vec3f(0.0))) {
            color += direct * sun_open(in.world, surface.geometric_normal, facet, geometric_n_dot_l, view_depth, in.clip.xy);
        }
    }
    let contact = select(mix(1.0, ambient_occlusion(in.clip.xy), 0.6), 1.0, TRACED);
    color += point_lighting(shaded, n, v, in.world, facet, in.clip.xy, view_depth) * contact;
    for (var index = 0u; LAMPS && index < shading.counts.y; index++) {
        let aim = lamp_aim(index, in.world, in.clip.xy, 16u + index);
        let light = lamp_lighting(index, shaded, n, v, in.world, aim);
        if (any(light > vec3f(0.0))) {
            color += light * contact * lamp_open(index, in.world, facet, aim.xyz, in.clip.xy);
        }
    }
    color += surroundings(shaded, n, surface.geometric_normal, facet, v, in.world, in.clip.xy, surface.occlusion);
    if (GLASS && LAYER == 0u && clear > 0.0) {
        color += beyond_glass(glass, in.world, n, facet, v, alpha, in.clip.xy) * surface.base_color.rgb * (vec3f(1.0) - returned) * clear;
    }
    color += surface.emissive;
    if (LAYER == 2u) {
        return color * (1.0 - fog_amount(-v, distance));
    }
    return mix(color, fog_color(-v), fog_amount(-v, distance));
}

@fragment
fn fs_forward(in: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let surface = material_surface(in, front);
    let alpha = filtered_alpha(surface.normal, surface.perceptual_roughness);
    let flat_normal = normalize(cross(dpdx(in.world), dpdy(in.world)));
    if (ALPHA_MASK && surface.base_color.a < surface.alpha_cutoff) {
        discard;
    }
    return vec4f(shade_surface(in, surface, alpha, flat_normal), 1.0);
}

@fragment
fn fs_sky(in: FullscreenOut) -> @location(0) vec4f {
    let ndc = vec2f(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let far = frame.inv_view_proj * vec4f(ndc, 1e-6, 1.0);
    let direction = normalize(far.xyz / far.w - frame.position.xyz);
    let lookup = rotate_environment(direction, shading.rotation);
    let around = textureSampleLevel(radiance_cube, linear_clamp, lookup, shading.rotation.z).rgb * shading.environment.z;
    let sky = select(around, shading.backdrop.rgb, shading.backdrop.a > 0.0);
    return vec4f(mix(sky, fog_color(direction), fog_amount(direction, 2000.0) * shading.atmosphere.z), 1.0);
}
