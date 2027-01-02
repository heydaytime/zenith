const MIN_ALPHA: f32 = 0.0016;
const SPECULAR_AA_VARIANCE: f32 = 0.15;
const SPECULAR_AA_THRESHOLD: f32 = 0.2;

fn pow5(x: f32) -> f32 {
    let x2 = x * x;
    return x2 * x2 * x;
}

fn d_ggx(n_dot_h: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let f = (n_dot_h * a2 - n_dot_h) * n_dot_h + 1.0;
    return a2 / (PI * f * f);
}

fn v_smith_ggx_correlated(n_dot_v: f32, n_dot_l: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let lambda_v = n_dot_l * sqrt((n_dot_v - a2 * n_dot_v) * n_dot_v + a2);
    let lambda_l = n_dot_v * sqrt((n_dot_l - a2 * n_dot_l) * n_dot_l + a2);
    return 0.5 / max(lambda_v + lambda_l, 1e-7);
}

fn f_schlick(f0: vec3f, f90: f32, v_dot_h: f32) -> vec3f {
    return f0 + (vec3f(f90) - f0) * pow5(1.0 - v_dot_h);
}

fn f_schlick_scalar(f0: f32, f90: f32, v_dot_h: f32) -> f32 {
    return f0 + (f90 - f0) * pow5(1.0 - v_dot_h);
}

fn fd_burley(n_dot_v: f32, n_dot_l: f32, l_dot_h: f32, alpha: f32) -> f32 {
    let f90 = 0.5 + 2.0 * alpha * l_dot_h * l_dot_h;
    return f_schlick_scalar(1.0, f90, n_dot_l) * f_schlick_scalar(1.0, f90, n_dot_v) / PI;
}

fn filtered_alpha(normal: vec3f, perceptual_roughness: f32) -> f32 {
    let du = dpdx(normal);
    let dv = dpdy(normal);
    let variance = SPECULAR_AA_VARIANCE * (dot(du, du) + dot(dv, dv));
    let kernel = min(2.0 * variance, SPECULAR_AA_THRESHOLD);
    let alpha = perceptual_roughness * perceptual_roughness;
    return max(sqrt(clamp(alpha * alpha + kernel, 0.0, 1.0)), MIN_ALPHA);
}

struct Shaded {
    diffuse_color: vec3f,
    lit_color: vec3f,
    f0: vec3f,
    f90: f32,
    alpha: f32,
    perceptual_roughness: f32,
    energy_compensation: vec3f,
    dfg: vec2f,
    n_dot_v: f32,
    coat: f32,
    coat_alpha: f32,
    coat_f0: f32,
    coat_normal: vec3f,
}

override COATED: bool = true;
override GLASS: bool = true;
override LAYER: u32 = 0u;

fn pane_tint(material: u32, base: vec3f) -> vec3f {
    let through = exp(-materials[material].absorption);
    return select(base, through, (materials[material].flags & FLAG_BLENDED) != 0u);
}

fn fresnel_of(cosine: f32, into: f32) -> f32 {
    let bent = (1.0 - cosine * cosine) / (into * into);
    if (bent >= 1.0) {
        return 1.0;
    }
    let beyond = sqrt(1.0 - bent);
    let across = (cosine - into * beyond) / (cosine + into * beyond);
    let along = (into * cosine - beyond) / (into * cosine + beyond);
    return 0.5 * (across * across + along * along);
}

fn coat_absorption(albedo: vec3f, roughness: f32, seen: f32, ior: f32) -> vec3f {
    let average = (ior - 1.0) / (4.08567 + 1.00071 * ior);
    let held = mix(seen, 1.0 - (1.0 - average) / (ior * ior), roughness);
    return (1.0 - held) / (vec3f(1.0) - albedo * held);
}

fn under_coat(shaded: Shaded, base: vec3f, v: vec3f, l: vec3f, alpha: f32) -> vec3f {
    if (!COATED || shaded.coat <= 0.0) {
        return base;
    }
    let h = normalize(v + l);
    let n = shaded.coat_normal;
    let n_dot_l = clamp(dot(n, l), 0.0, 1.0);
    let n_dot_v = max(dot(n, v), 1e-4);
    let fresnel = f_schlick_scalar(shaded.coat_f0, 1.0, clamp(dot(l, h), 0.0, 1.0)) * shaded.coat;
    let specular = d_ggx(clamp(dot(n, h), 0.0, 1.0), alpha) * v_smith_ggx_correlated(n_dot_v, n_dot_l, alpha);
    return base * (1.0 - fresnel) + vec3f(specular * fresnel * n_dot_l);
}

fn direct_light(shaded: Shaded, n: vec3f, v: vec3f, l: vec3f, alpha: f32) -> vec3f {
    let h = normalize(v + l);
    let n_dot_l = clamp(dot(n, l), 0.0, 1.0);
    let n_dot_h = clamp(dot(n, h), 0.0, 1.0);
    let l_dot_h = clamp(dot(l, h), 0.0, 1.0);
    let d = d_ggx(n_dot_h, alpha);
    let vis = v_smith_ggx_correlated(shaded.n_dot_v, n_dot_l, alpha);
    let f = f_schlick(shaded.f0, shaded.f90, l_dot_h);
    let specular = d * vis * f * shaded.energy_compensation;
    var diffuse = shaded.lit_color / PI;
    if (!TRACED) {
        diffuse = shaded.lit_color * fd_burley(shaded.n_dot_v, n_dot_l, l_dot_h, shaded.alpha);
    }
    return under_coat(shaded, (diffuse + specular) * n_dot_l, v, l, shaded.coat_alpha);
}

fn point_light(shaded: Shaded, n: vec3f, v: vec3f, l: vec3f, alpha: f32) -> vec3f {
    let h = normalize(v + l);
    let n_dot_l = clamp(dot(n, l), 0.0, 1.0);
    let n_dot_h = clamp(dot(n, h), 0.0, 1.0);
    let l_dot_h = clamp(dot(l, h), 0.0, 1.0);
    let specular = d_ggx(n_dot_h, alpha) * v_smith_ggx_correlated(shaded.n_dot_v, n_dot_l, alpha)
        * f_schlick(shaded.f0, shaded.f90, l_dot_h) * shaded.energy_compensation;
    let base = (shaded.lit_color * (1.0 / PI) + specular) * n_dot_l;
    return under_coat(shaded, base, v, l, min(shaded.coat_alpha + alpha - shaded.alpha, 1.0));
}
