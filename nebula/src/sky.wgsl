struct NebulaSky {
    stars: vec4f,
    light: vec4f,
    flash: vec4f,
}

@group(1) @binding(0) var particles: texture_2d<f32>;
@group(1) @binding(1) var haze_half: texture_2d<f32>;
@group(1) @binding(2) var haze_quarter: texture_2d<f32>;
@group(1) @binding(3) var haze_eighth: texture_2d<f32>;
@group(1) @binding(4) var<uniform> sky: NebulaSky;

const NEBULA_STAR_SCALE: f32 = 420.0;

fn nebula_view_direction(uv: vec2f) -> vec3f {
    let ndc = vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 1.0);
    let point = frame.inv_view_proj * ndc;
    return normalize(point.xyz / point.w - frame.position.xyz);
}

fn nebula_star(cell: vec3i, direction: vec3f, sigma: f32) -> vec3f {
    let bits = bitcast<vec3u>(cell);
    let h = pcg(bits.x ^ pcg(bits.y ^ pcg(bits.z + 0x51ed27u)));
    if (hash_unit(h) > sky.stars.y) {
        return vec3f(0.0);
    }
    let jitter = vec3f(hash_unit(pcg(h + 1u)), hash_unit(pcg(h + 2u)), hash_unit(pcg(h + 3u)));
    let star = normalize(vec3f(cell) + 0.2 + jitter * 0.6);
    let facing = dot(direction, star);
    let angle2 = max(1.0 - facing * facing, 0.0);
    let magnitude = 0.012 + pow(hash_unit(pcg(h + 4u)), 14.0) * 1.6;
    let tint = mix(vec3f(1.0, 0.74, 0.52), vec3f(0.66, 0.8, 1.0), hash_unit(pcg(h + 5u)));
    let lit = select(0.0, 1.0, facing > 0.0);
    return tint * (magnitude * lit * exp(-angle2 / (2.0 * sigma * sigma)));
}

fn nebula_stars(direction: vec3f) -> vec3f {
    let pixel = 2.0 / (frame.proj[1][1] * frame.viewport.y);
    let sigma = pixel * 0.62;
    let p = direction * NEBULA_STAR_SCALE;
    let base = vec3i(floor(p - 0.5));
    var light = vec3f(0.0);
    for (var corner = 0u; corner < 8u; corner++) {
        let offset = vec3i(vec3u(corner & 1u, (corner >> 1u) & 1u, (corner >> 2u) & 1u));
        light += nebula_star(base + offset, direction, sigma);
    }
    return light * sky.stars.x;
}

fn nebula_tent(source: texture_2d<f32>, uv: vec2f) -> vec3f {
    let step = 0.5 / vec2f(textureDimensions(source));
    let a = textureSampleLevel(source, linear_clamp, uv + vec2f(-step.x, -step.y), 0.0).rgb;
    let b = textureSampleLevel(source, linear_clamp, uv + vec2f(step.x, -step.y), 0.0).rgb;
    let c = textureSampleLevel(source, linear_clamp, uv + vec2f(-step.x, step.y), 0.0).rgb;
    let d = textureSampleLevel(source, linear_clamp, uv + vec2f(step.x, step.y), 0.0).rgb;
    return (a + b + c + d) * 0.25;
}

fn nebula_stretch(light: vec3f) -> vec3f {
    let k = sky.light.x;
    let level = luminance(light) * k;
    if (level < 1.0e-5) {
        return light;
    }
    return light * (asinh(level) / level);
}

fn nebula_flash(direction: vec3f) -> vec3f {
    if (sky.flash.w <= 0.0) {
        return vec3f(0.0);
    }
    let toward = normalize(sky.flash.xyz - frame.position.xyz);
    let facing = dot(direction, toward);
    let angle2 = max(1.0 - facing * facing, 0.0) * select(0.0, 1.0, facing > 0.0) + select(4.0, 0.0, facing > 0.0);
    let core = exp(-angle2 / 0.0004);
    let halo = exp(-angle2 / 0.012) * 0.25;
    return vec3f(1.0, 0.86, 0.7) * (sky.flash.w * (core + halo));
}

@fragment
fn nebula_sky(in: FullscreenOut) -> @location(0) vec4f {
    let sharp = textureLoad(particles, vec2i(in.position.xy), 0).rgb;
    let haze = nebula_tent(haze_half, in.uv) + nebula_tent(haze_quarter, in.uv) + nebula_tent(haze_eighth, in.uv);
    let light = max(sharp + haze, vec3f(0.0));
    let direction = nebula_view_direction(in.uv);
    let stars = nebula_stars(direction) + nebula_flash(direction);
    return vec4f(nebula_stretch(light + stars), 1.0);
}
