struct Lamp {
    center: vec3f,
    kind: u32,
    across: vec3f,
    half_width: f32,
    up: vec3f,
    half_height: f32,
    light: vec3f,
    reach: f32,
    cone: vec2f,
    pad: vec2f,
}

const LAMP_DISC: u32 = 1u;
const LAMP_SPOT: u32 = 2u;
const LAMP_SHAPE: u32 = 0xffu;
const LAMP_TWO_SIDED: u32 = 0x100u;
const LAMP_SHADOWS: u32 = 0x200u;
const LAMP_MATTE: u32 = 0x400u;
const DISC_CORNERS: u32 = 12u;
const DISC_REACH: f32 = 1.0233267;
const FIT_SIDE: f32 = 32.0;

override LAMPS: bool = true;

@group(3) @binding(10) var<uniform> lamps: array<Lamp, 64>;
@group(3) @binding(11) var lamp_fit: texture_2d<f32>;

fn lamp_shape(index: u32) -> u32 {
    return lamps[index].kind & LAMP_SHAPE;
}

fn lamp_facing(index: u32) -> vec3f {
    return cross(lamps[index].up, lamps[index].across);
}

fn lamp_corner(index: u32, corner: u32) -> vec3f {
    var at = vec2f(select(-1.0, 1.0, corner == 1u || corner == 2u), select(-1.0, 1.0, corner >= 2u));
    if (lamp_shape(index) == LAMP_DISC) {
        let angle = f32(corner) * TAU / f32(DISC_CORNERS);
        at = vec2f(cos(angle), sin(angle)) * DISC_REACH;
    }
    return lamps[index].center
        + lamps[index].across * (at.x * lamps[index].half_width)
        + lamps[index].up * (at.y * lamps[index].half_height);
}

fn edge_share(a: vec3f, b: vec3f) -> f32 {
    let x = dot(a, b);
    let y = abs(x);
    let top = 0.8543985 + (0.4965155 + 0.0145206 * y) * y;
    let bottom = 3.4175940 + (4.1616724 + y) * y;
    let near = top / bottom;
    let far = 0.5 * inverseSqrt(max(1.0 - x * x, 1e-7)) - near;
    return (a.x * b.y - a.y * b.x) * select(far, near, x > 0.0);
}

fn lamp_share(index: u32, world: vec3f, into_lobe: mat3x3f) -> f32 {
    let corners = select(4u, DISC_CORNERS, lamp_shape(index) == LAMP_DISC);
    var from_corner = into_lobe * (lamp_corner(index, corners - 1u) - world);
    var sum = 0.0;
    var rises = vec3f(0.0);
    var sets = vec3f(0.0);
    var crossed = false;
    for (var corner = 0u; corner < corners; corner++) {
        let to_corner = into_lobe * (lamp_corner(index, corner) - world);
        if (from_corner.z > 0.0 || to_corner.z > 0.0) {
            var a = from_corner;
            var b = to_corner;
            let level = mix(a, b, clamp(a.z / (a.z - b.z), 0.0, 1.0));
            if (a.z <= 0.0) {
                a = level;
                rises = normalize(level);
                crossed = true;
            }
            if (b.z <= 0.0) {
                b = level;
                sets = normalize(level);
                crossed = true;
            }
            sum += edge_share(normalize(a), normalize(b));
        }
        from_corner = to_corner;
    }
    if (crossed) {
        sum += edge_share(sets, rises);
    }
    return abs(sum);
}

fn surface_frame(n: vec3f, v: vec3f) -> mat3x3f {
    let slant = v - n * dot(n, v);
    let length_squared = dot(slant, slant);
    let fallback = normalize(select(vec3f(n.z, 0.0, -n.x), vec3f(0.0, -n.z, n.y), abs(n.x) < 0.5 && abs(n.z) < 0.5));
    let x = select(fallback, slant * inverseSqrt(max(length_squared, 1e-20)), length_squared > 1e-8);
    return transpose(mat3x3f(x, cross(n, x), n));
}

fn lobe_fit(n_dot_v: f32, roughness: f32) -> mat3x3f {
    let at = vec2f(sqrt(1.0 - min(n_dot_v, 1.0)), roughness);
    let fit = textureSampleLevel(lamp_fit, linear_clamp, (at * (FIT_SIDE - 1.0) + 0.5) / FIT_SIDE, 0.0);
    return mat3x3f(vec3f(fit.x, 0.0, fit.z), vec3f(0.0, 1.0, 0.0), vec3f(fit.y, 0.0, fit.w));
}

fn lamp_window(index: u32, distance_squared: f32) -> f32 {
    let reach = lamps[index].reach;
    if (reach <= 0.0) {
        return 1.0;
    }
    let ratio = distance_squared / (reach * reach);
    let window = clamp(1.0 - ratio * ratio, 0.0, 1.0);
    return window * window;
}

fn spot_light(index: u32, to_light: vec3f) -> vec3f {
    let distance_squared = max(dot(to_light, to_light), 1e-4);
    let aim = -dot(to_light, lamp_facing(index)) * inverseSqrt(distance_squared);
    let edge = clamp(aim * lamps[index].cone.x + lamps[index].cone.y, 0.0, 1.0);
    return lamps[index].light * (edge * edge * (3.0 - 2.0 * edge) * lamp_window(index, distance_squared) / distance_squared);
}

fn lamp_reaches(index: u32, to_light: vec3f) -> bool {
    return (lamps[index].kind & LAMP_TWO_SIDED) != 0u || dot(to_light, lamp_facing(index)) < 0.0;
}

fn lamp_diffuse(index: u32, n: vec3f, world: vec3f, aim: vec4f) -> vec3f {
    let to_light = lamps[index].center - world;
    if (lamp_shape(index) == LAMP_SPOT) {
        return spot_light(index, to_light) * (aim.w * max(dot(n, normalize(aim.xyz - world)), 0.0) / PI);
    }
    if (!lamp_reaches(index, to_light)) {
        return vec3f(0.0);
    }
    let window = lamp_window(index, dot(to_light, to_light));
    return lamps[index].light * (lamp_share(index, world, surface_frame(n, n)) * window);
}

fn lamp_lighting(index: u32, shaded: Shaded, n: vec3f, v: vec3f, world: vec3f, aim: vec4f) -> vec3f {
    if ((lamps[index].kind & LAMP_MATTE) != 0u) {
        return shaded.lit_color * (1.0 - shaded.coat * f_schlick_scalar(shaded.coat_f0, 1.0, shaded.n_dot_v)) * lamp_diffuse(index, n, world, aim);
    }
    let to_light = lamps[index].center - world;
    if (lamp_shape(index) == LAMP_SPOT) {
        let inverse_distance = inverseSqrt(max(dot(to_light, to_light), 1e-6));
        let alpha = min(shaded.alpha + 0.5 * lamps[index].half_width * inverse_distance, 1.0);
        return point_light(shaded, n, v, normalize(aim.xyz - world), alpha) * spot_light(index, to_light) * aim.w;
    }
    if (!lamp_reaches(index, to_light)) {
        return vec3f(0.0);
    }
    let frame_of_n = surface_frame(n, v);
    let response = mix(shaded.dfg.xxx, shaded.dfg.yyy, shaded.f0) * shaded.energy_compensation;
    let lobe = lobe_fit(shaded.n_dot_v, shaded.perceptual_roughness) * frame_of_n;
    var base = shaded.lit_color * lamp_share(index, world, frame_of_n) + response * lamp_share(index, world, lobe);
    if (COATED && shaded.coat > 0.0) {
        let n_dot_v = max(dot(shaded.coat_normal, v), 1e-4);
        let roughness = sqrt(shaded.coat_alpha);
        let dfg = textureSampleLevel(dfg_lut, linear_clamp, vec2f(n_dot_v, roughness), 0.0).xy;
        let coat = mix(dfg.x, dfg.y, shaded.coat_f0) * shaded.coat;
        let coat_lobe = lobe_fit(n_dot_v, roughness) * surface_frame(shaded.coat_normal, v);
        base = base * (1.0 - coat) + vec3f(coat * lamp_share(index, world, coat_lobe));
    }
    return base * lamps[index].light * lamp_window(index, dot(to_light, to_light));
}
