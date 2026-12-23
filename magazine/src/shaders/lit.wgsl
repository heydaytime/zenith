@group(2) @binding(0) var shadow_map: texture_depth_2d;
@group(2) @binding(1) var shadow_compare: sampler_comparison;
@group(2) @binding(2) var specular_cube: texture_cube<f32>;
@group(2) @binding(3) var irradiance_cube: texture_cube<f32>;
@group(2) @binding(4) var ao_map: texture_2d<f32>;
@group(2) @binding(5) var reflection_map: texture_2d<f32>;
@group(2) @binding(6) var print_sampler: sampler;
@group(2) @binding(7) var shadow_mask: texture_2d<f32>;
@group(3) @binding(0) var top_print: texture_2d<f32>;
@group(3) @binding(1) var bottom_print: texture_2d<f32>;

override REFLECTED: bool = false;
override AMBIENT_OCCLUSION: bool = true;

const PAPER_SHEET: f32 = 0.00036;
const COAT_F0: f32 = 0.04;
const PAGE_SIZE: vec2f = vec2f(0.75, 1.0);
const TABLE_BOUNCE: f32 = 0.15;
const EDGE_TONE: vec3f = vec3f(0.97, 0.95, 0.91);
const PRINT_FOOTPRINT: f32 = 0.7;

struct Footprint {
    dp_dx: vec3f,
    dp_dy: vec3f,
    duv_dx: vec2f,
    duv_dy: vec2f,
    coat: f32,
}

struct Material {
    albedo: vec3f,
    roughness: f32,
    coat: f32,
    coat_roughness: f32,
    sheen: f32,
    translucency: f32,
    ghost: vec3f,
}

fn hash2(p: vec2f) -> f32 {
    let q = fract(p * vec2f(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

fn value_noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2f(1.0, 0.0));
    let c = hash2(i + vec2f(0.0, 1.0));
    let d = hash2(i + vec2f(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn interleaved_noise(pixel: vec2f) -> f32 {
    let p = pixel + 5.588238 * (frame.time.z % 64.0);
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
}

fn environment_direction(direction: vec3f) -> vec3f {
    let c = scene.environment.y;
    let s = scene.environment.z;
    return vec3f(c * direction.x - s * direction.z, direction.y, s * direction.x + c * direction.z);
}

fn environment_specular(direction: vec3f, roughness: f32) -> vec3f {
    let lod = sqrt(clamp(roughness, 0.0, 1.0)) * scene.environment.w;
    return textureSampleLevel(specular_cube, linear_clamp, environment_direction(direction), lod).rgb * scene.environment.x;
}

fn environment_irradiance(normal: vec3f) -> vec3f {
    return textureSampleLevel(irradiance_cube, linear_clamp, environment_direction(normal), 0.0).rgb * scene.environment.x;
}

fn environment_brdf(roughness: f32, n_dot_v: f32) -> vec2f {
    let c0 = vec4f(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4f(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * n_dot_v)) * r.x + r.y;
    return vec2f(-1.04, 1.04) * a004 + r.zw;
}

fn fresnel(f0: f32, cosine: f32) -> f32 {
    let x = 1.0 - clamp(cosine, 0.0, 1.0);
    let x2 = x * x;
    return f0 + (1.0 - f0) * x2 * x2 * x;
}

fn charlie(n_dot_h: f32, roughness: f32) -> f32 {
    let inverse = 1.0 / max(roughness, 0.05);
    let sin2 = max(1.0 - n_dot_h * n_dot_h, 1e-4);
    return (2.0 + inverse) * pow(sin2, inverse * 0.5) / TAU;
}

fn sheen_light(normal: vec3f, view: vec3f, light: vec3f, roughness: f32) -> f32 {
    let half_vector = normalize(view + light);
    let n_dot_l = max(dot(normal, light), 0.0);
    let n_dot_v = max(dot(normal, view), 1e-3);
    let visibility = 1.0 / (4.0 * (n_dot_l + n_dot_v - n_dot_l * n_dot_v));
    return charlie(max(dot(normal, half_vector), 0.0), roughness) * visibility * n_dot_l;
}

fn shade(world: vec3f, normal: vec3f, coat_normal: vec3f, view: vec3f, material: Material, ao: f32, position: vec4f) -> vec3f {
    let n_dot_v = max(dot(normal, view), 1e-3);
    let key = key_light(world);
    let n_dot_l = dot(normal, key.direction);
    var shadow = 1.0;
    if (key_lit(key)) {
        shadow = surface_shadow(world, select(-normal, normal, n_dot_l >= 0.0), position);
    }
    let fill_direction = scene.fill.xyz;
    let kick_direction = scene.kicker.xyz;
    let fill_cos = dot(normal, fill_direction);
    let kick_cos = dot(normal, kick_direction);
    let front = key.irradiance * max(n_dot_l, 0.0) * shadow
        + scene.fill.w * max(fill_cos, 0.0)
        + scene.kicker.w * max(kick_cos, 0.0);
    let coat_fresnel = fresnel(COAT_F0, max(dot(coat_normal, view), 1e-3)) * material.coat;
    let under_coat = 1.0 - coat_fresnel;
    let irradiance = environment_irradiance(normal);
    var color = material.albedo * (front / PI + irradiance * ao) * under_coat;
    if (material.translucency > 0.0) {
        let behind = key.irradiance * max(-n_dot_l, 0.0) * shadow
            + scene.fill.w * max(-fill_cos, 0.0)
            + scene.kicker.w * max(-kick_cos, 0.0);
        color += material.ghost * material.translucency * (behind / PI + environment_irradiance(-normal) * ao * 0.5);
    }
    if (material.sheen > 0.0) {
        color += material.sheen * (
            key.irradiance * sheen_light(normal, view, key.direction, 0.5) * shadow
            + scene.kicker.w * sheen_light(normal, view, kick_direction, 0.5)
            + irradiance * ao * pow(1.0 - n_dot_v, 4.0) * 0.6
        );
    }
    let reflected = reflect(-view, normal);
    let key_facing = smoothstep(0.82, 0.97, dot(reflected, key.direction));
    let occlusion = clamp(pow(n_dot_v + ao, exp2(-16.0 * material.roughness - 1.0)) - 1.0 + ao, 0.0, 1.0);
    let specular_visibility = occlusion * mix(1.0, shadow, key_facing);
    let base_brdf = environment_brdf(material.roughness, n_dot_v);
    color += environment_specular(reflected, material.roughness) * (COAT_F0 * base_brdf.x + base_brdf.y) * specular_visibility * under_coat * (1.0 - material.coat);
    if (material.coat > 0.0) {
        let coat_view = max(dot(coat_normal, view), 1e-3);
        let coat_reflected = reflect(-view, coat_normal);
        let coat_brdf = environment_brdf(material.coat_roughness, coat_view);
        let coat_facing = smoothstep(0.82, 0.97, dot(coat_reflected, key.direction));
        let coat_visibility = occlusion * mix(1.0, shadow, coat_facing);
        color += environment_specular(coat_reflected, material.coat_roughness) * (COAT_F0 * coat_brdf.x + coat_brdf.y) * material.coat * coat_visibility;
    }
    return color;
}

fn eye() -> vec3f {
    if (REFLECTED) {
        return mirror_y(frame.position.xyz);
    }
    return frame.position.xyz;
}

fn screen_shadow(position: vec4f) -> f32 {
    let step = scene.screen.x;
    let size = min(vec2i(textureDimensions(shadow_mask)), vec2i(ceil(frame.viewport.xy / step)));
    let distance = frame.position.w / max(position.z, 1e-7);
    let half = (position.xy - floor(step * 0.5) - 0.5) / step;
    let base = vec2i(floor(half));
    let f = half - floor(half);
    var sum = 0.0;
    var total = 0.0;
    var nearest = 1.0;
    var nearest_gap = 1e30;
    for (var i = 0; i < 4; i++) {
        let offset = vec2i(i & 1, i >> 1u);
        let tap = textureLoad(shadow_mask, clamp(base + offset, vec2i(0), size - 1), 0);
        let bilinear = mix(1.0 - f.x, f.x, f32(offset.x)) * mix(1.0 - f.y, f.y, f32(offset.y));
        let gap = abs(tap.y - distance) / distance;
        let weight = bilinear * exp(-gap * 50.0);
        sum += tap.x * weight;
        total += weight;
        if (gap < nearest_gap) {
            nearest_gap = gap;
            nearest = tap.x;
        }
    }
    return select(nearest, sum / total, total > 1e-3);
}

fn surface_shadow(world: vec3f, toward_light: vec3f, position: vec4f) -> f32 {
    if (REFLECTED) {
        return hard_shadow(world, toward_light);
    }
    return screen_shadow(position);
}

fn screen_ao(position: vec4f) -> f32 {
    if (REFLECTED || !AMBIENT_OCCLUSION) {
        return 1.0;
    }
    return textureLoad(ao_map, vec2i(position.xy), 0).r;
}

fn edge_tone(sheet: Sheet, edge: vec2f, edge_width: f32) -> f32 {
    let count = max(round(sheet.info.x / PAPER_SHEET), 1.0);
    let position = edge.y * count;
    let line = floor(position);
    let within = fract(position);
    let fine = 0.84 + 0.16 * hash2(vec2f(line + sheet.info.w * 97.0, sheet.info.w));
    let gap = smoothstep(0.0, 0.2, within) * smoothstep(1.0, 0.8, within);
    let lines = mix(fine * mix(0.72, 1.0, gap), 0.87, clamp(edge_width * count * 1.5, 0.0, 1.0));
    let leaf = 0.93 + 0.07 * hash2(vec2f(sheet.info.w * 1.37, 3.7));
    let wave = 0.96 + 0.04 * value_noise(vec2f(edge.x * 180.0, sheet.info.w * 1.7));
    let seam_width = max(edge_width * 1.5, 0.04);
    let seam = smoothstep(0.0, seam_width, edge.y) * smoothstep(1.0, 1.0 - seam_width, edge.y);
    let seam_shade = mix(1.0, mix(0.72, 1.0, seam), clamp(1.0 - edge_width * 3.0, 0.0, 1.0));
    return lines * leaf * wave * seam_shade;
}

fn coat_normal(normal: vec3f, uv: vec2f, footprint: Footprint, amount: f32) -> vec3f {
    let perp_y = cross(footprint.dp_dy, normal);
    let perp_x = cross(normal, footprint.dp_dx);
    let tangent = perp_y * footprint.duv_dx.x + perp_x * footprint.duv_dy.x;
    let bitangent = perp_y * footprint.duv_dx.y + perp_x * footprint.duv_dy.y;
    let scale = inverseSqrt(max(max(dot(tangent, tangent), dot(bitangent, bitangent)), 1e-12));
    let p = uv * PAGE_SIZE * 260.0;
    let e = 0.35;
    let h = value_noise(p) + 0.5 * value_noise(p * 2.13 + 7.0);
    let hx = value_noise(p + vec2f(e, 0.0)) + 0.5 * value_noise((p + vec2f(e, 0.0)) * 2.13 + 7.0);
    let hy = value_noise(p + vec2f(0.0, e)) + 0.5 * value_noise((p + vec2f(0.0, e)) * 2.13 + 7.0);
    let gradient = vec2f(hx - h, hy - h) / e;
    let fade = 1.0 - smoothstep(0.6, 1.6, footprint.coat);
    let tilt = gradient * amount * fade;
    return normalize(normal - (tangent * tilt.x + bitangent * tilt.y) * scale);
}

struct LitOut {
    @location(0) color: vec4f,
}

@fragment
fn fs_sheet(in: SurfaceOut) -> LitOut {
    if (REFLECTED && in.world.y < 0.0) {
        discard;
    }
    let sheet = sheets[in.ids.x];
    let face = in.ids.y;
    let kind = u32(sheet.info.z + 0.5);
    let native = step(1.0, texture_footprint());
    let jitter = vec2f(frame.jitter.x * frame.viewport.x, -frame.jitter.y * frame.viewport.y) * 0.5 * native;
    let duv_dx = dpdx(in.uv);
    let duv_dy = dpdy(in.uv);
    let edge_width = fwidth(in.edge.y);
    var footprint: Footprint;
    footprint.dp_dx = dpdx(in.world);
    footprint.dp_dy = dpdy(in.world);
    footprint.duv_dx = duv_dx;
    footprint.duv_dy = duv_dy;
    footprint.coat = length(fwidth(in.uv * PAGE_SIZE * 260.0));
    let fibre_point = in.uv * PAGE_SIZE * vec2f(1400.0, 1100.0);
    let fibre_fade = 1.0 - smoothstep(0.5, 1.5, length(fwidth(fibre_point)));
    let print_footprint = PRINT_FOOTPRINT * texture_footprint();
    let print_uv = in.uv + duv_dx * jitter.x + duv_dy * jitter.y;
    let print_dx = duv_dx * print_footprint;
    let print_dy = duv_dy * print_footprint;
    let ghost_uv = vec2f(1.0 - print_uv.x, print_uv.y);
    let ghost_scale = 14.0;
    let ghost_dx = duv_dx * ghost_scale + vec2f(0.004, 0.0);
    let ghost_dy = duv_dy * ghost_scale + vec2f(0.0, 0.004);
    let paper = scene.paper.rgb;
    var material: Material;
    material.roughness = 0.62;
    material.coat = 0.0;
    material.coat_roughness = 0.08;
    material.sheen = 0.0;
    material.translucency = 0.0;
    material.ghost = vec3f(0.0);
    var normal = normalize(in.normal);
    var coat = normal;
    let on_top = face == FACE_TOP;
    let on_bottom = face == FACE_BOTTOM;
    if (on_top || on_bottom) {
        let textured = select(sheet.look.y, sheet.look.x, on_top) > 0.5;
        let other_textured = select(sheet.look.x, sheet.look.y, on_top) > 0.5;
        let gloss = select(sheet.look.w, sheet.look.z, on_top);
        var albedo = paper;
        if (textured && on_top) {
            albedo = textureSampleGrad(top_print, print_sampler, print_uv, print_dx, print_dy).rgb;
        } else if (textured) {
            albedo = textureSampleGrad(bottom_print, print_sampler, print_uv, print_dx, print_dy).rgb;
        }
        if (gloss > 0.0) {
            material.albedo = albedo;
            material.roughness = mix(0.5, 0.32, gloss);
            material.coat = gloss;
            material.coat_roughness = mix(0.16, 0.07, gloss);
            let peel = coat_normal(normal, in.uv, footprint, 0.0035);
            coat = normalize(mix(normal, peel, gloss));
        } else {
            var other_ink = vec3f(1.0);
            if (other_textured && on_top) {
                other_ink = textureSampleGrad(bottom_print, print_sampler, ghost_uv, ghost_dx, ghost_dy).rgb / max(paper, vec3f(0.02));
            } else if (other_textured) {
                other_ink = textureSampleGrad(top_print, print_sampler, ghost_uv, ghost_dx, ghost_dy).rgb / max(paper, vec3f(0.02));
            }
            let fibre = 1.0 + (0.045 * (value_noise(fibre_point) - 0.5) + 0.03 * (value_noise(fibre_point * 0.21 + 3.0) - 0.5)) * mix(0.4, 1.0, fibre_fade);
            let show_through = mix(vec3f(1.0), clamp(other_ink, vec3f(0.0), vec3f(1.0)), 0.07);
            material.albedo = albedo * show_through * fibre;
            material.sheen = 0.06;
            if (kind == KIND_LEAF) {
                material.translucency = 0.32;
                material.ghost = paper * clamp(other_ink, vec3f(0.0), vec3f(1.0)) * mix(vec3f(1.0), albedo / max(paper, vec3f(0.02)), 0.35);
            }
        }
    } else {
        let tone = edge_tone(sheet, in.edge, edge_width);
        var stock = paper;
        if (kind != KIND_LEAF) {
            stock = mix(paper, vec3f(0.92, 0.91, 0.88), 0.5);
        }
        material.albedo = stock * tone * EDGE_TONE;
        material.roughness = 0.75;
        material.sheen = 0.04;
    }
    let view = normalize(eye() - in.world);
    if (dot(normal, view) < 0.0 && (on_top || on_bottom)) {
        normal = -normal;
        coat = -coat;
    }
    let color = shade(in.world, normal, coat, view, material, screen_ao(in.clip), in.clip);
    var out: LitOut;
    out.color = vec4f(color, in.world.y + 1e-3);
    return out;
}

fn reflection_sample(uv: vec2f, radius: vec2f) -> vec4f {
    var total = vec4f(0.0);
    let phase = interleaved_noise(uv * frame.viewport.xy) * TAU;
    for (var index = 0u; index < 8u; index++) {
        let sample = textureSampleLevel(reflection_map, linear_clamp, uv + vogel(index, 8u, phase) * radius, 0.0);
        let covered = select(0.0, 1.0, sample.a > 0.0);
        total += vec4f(sample.rgb * covered, covered);
    }
    return total / 8.0;
}

@fragment
fn fs_table(in: SurfaceOut) -> LitOut {
    let world = in.world;
    let view = normalize(frame.position.xyz - world);
    let normal = vec3f(0.0, 1.0, 0.0);
    let n_dot_v = max(view.y, 1e-3);
    let ao = screen_ao(in.clip);
    let key = key_light(world);
    var shadow = 1.0;
    if (key_lit(key)) {
        shadow = screen_shadow(in.clip);
    }
    let grain = 0.97 + 0.03 * value_noise(world.xz * vec2f(12.0, 70.0) + vec2f(value_noise(world.xz * 3.0) * 4.0, 0.0));
    let albedo = scene.table.rgb * grain;
    let irradiance = key.irradiance * max(key.direction.y, 0.0) * shadow
        + scene.fill.w * max(scene.fill.y, 0.0) * TABLE_BOUNCE
        + scene.kicker.w * max(scene.kicker.y, 0.0) * TABLE_BOUNCE;
    let lacquer = fresnel(COAT_F0, n_dot_v);
    var color = albedo * (irradiance / PI + environment_irradiance(normal) * ao * 0.3) * (1.0 - lacquer);
    let reflected = reflect(-view, normal);
    let screen = in.clip.xy * frame.viewport.zw;
    let distance = length(frame.position.xyz - world);
    var mirrored = vec4f(0.0);
    if (scene.screen.y > 0.5) {
        let probe = textureSampleLevel(reflection_map, linear_clamp, screen, 0.0);
        let height = max(probe.a, 0.0);
        let blur = (0.004 + 0.06 * height) / max(distance, 0.1);
        let radius = vec2f(blur * frame.viewport.y * frame.viewport.z, blur);
        mirrored = reflection_sample(screen, radius);
    }
    let environment = environment_specular(reflected, 0.12) * scene.table.w;
    let brdf = environment_brdf(0.12, n_dot_v);
    let specular = COAT_F0 * brdf.x + brdf.y;
    let book = mirrored.rgb + environment * (1.0 - mirrored.a);
    color += book * specular * mix(1.0, ao, 0.5);
    var out: LitOut;
    out.color = vec4f(color, 0.0);
    return out;
}
