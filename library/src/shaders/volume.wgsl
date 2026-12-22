@group(2) @binding(0) var front_print: texture_2d<f32>;
@group(2) @binding(1) var front_relief: texture_2d<f32>;
@group(2) @binding(2) var spine_print: texture_2d<f32>;
@group(2) @binding(3) var spine_relief: texture_2d<f32>;
@group(2) @binding(4) var back_print: texture_2d<f32>;
@group(2) @binding(5) var back_relief: texture_2d<f32>;
@group(3) @binding(0) var cloth_map: texture_2d<f32>;
@group(3) @binding(1) var print_sampler: sampler;
@group(3) @binding(2) var cloth_sampler: sampler;

const FRONT: u32 = 0u;
const SPINE: u32 = 1u;
const BACK: u32 = 2u;
const LINING: u32 = 3u;
const LEAVES: u32 = 4u;
const FORE_EDGE: u32 = 5u;

const BOARD: f32 = 0.75;
const LEAF: f32 = 0.00125;
const RELIEF_DEPTH: f32 = 0.0021;
const KEY: vec3f = vec3f(-0.3127, 0.4781, 0.8208);
const KEY_LIGHT: f32 = 0.66;
const FILL: vec3f = vec3f(0.5803, 0.2321, 0.7806);
const FILL_LIGHT: f32 = 0.07;

struct CaseIn {
    @builtin(instance_index) volume: u32,
    @location(0) place: vec4f,
    @location(1) normal: vec4f,
    @location(2) uv: vec2f,
    @location(3) part: u32,
    @location(4) open: f32,
}

struct CaseOut {
    @builtin(position) position: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) open: f32,
    @location(4) @interpolate(flat) ids: vec2u,
}

@vertex
fn vs_case(in: CaseIn) -> CaseOut {
    let volume = volumes[in.volume];
    let half = volume.right.w;
    let local = vec3f(in.place.x + in.place.w * half, in.place.yz);
    let bent = normalize(vec3f(in.normal.x + in.normal.w / half, in.normal.yz) + vec3f(0.0, 0.0, 1e-6));
    let world = volume.origin.xyz + volume.right.xyz * local.x + volume.up.xyz * local.y + volume.toward.xyz * local.z;
    var out: CaseOut;
    out.position = frame.view_proj * vec4f(world, 1.0);
    out.world = world;
    out.normal = volume.right.xyz * bent.x + volume.up.xyz * bent.y + volume.toward.xyz * bent.z;
    out.uv = in.uv;
    if (in.part == SPINE) {
        out.uv.x = 0.5 + 0.5 * local.x / half;
    }
    if (in.part >= LEAVES) {
        out.uv.x = local.x;
    }
    out.open = in.open;
    out.ids = vec2u(in.volume, in.part);
    return out;
}

struct Stuff {
    tile: f32,
    bump: f32,
    rough: f32,
    sheen: f32,
    coat: f32,
    coat_rough: f32,
    tint: f32,
}

fn stuff(material: u32) -> Stuff {
    switch material {
        case 0u: { return Stuff(0.13, 0.8, 0.86, 0.26, 0.0, 0.5, 0.36); }
        case 1u: { return Stuff(0.098, 0.5, 0.6, 0.1, 0.16, 0.42, 0.2); }
        case 2u: { return Stuff(0.16, 1.0, 0.92, 0.3, 0.0, 0.5, 0.42); }
        case 3u: { return Stuff(0.19, 0.75, 0.5, 0.0, 0.5, 0.34, 0.5); }
        case 4u: { return Stuff(0.3, 0.3, 0.9, 0.12, 0.0, 0.5, 0.14); }
        case 5u: { return Stuff(0.24, 0.07, 0.55, 0.0, 0.55, 0.4, 0.0); }
        default: { return Stuff(0.3, 0.035, 0.42, 0.0, 1.0, 0.1, 0.0); }
    }
}

fn softbox(ray: vec3f, centre: vec3f, half: vec2f, blur: f32) -> f32 {
    let across = normalize(vec3f(centre.z, 0.0, -centre.x));
    let up = cross(centre, across);
    let facing = dot(ray, centre);
    let at = abs(vec2f(dot(ray, across), dot(ray, up))) / max(facing, 0.02);
    let edge = 1.0 - smoothstep(half - blur, half + blur, at);
    let spread = half / (half + 0.5 * blur);
    return edge.x * edge.y * spread.x * spread.y * smoothstep(0.0, 0.1, facing);
}

fn studio(ray: vec3f, rough: f32) -> f32 {
    let blur = 0.03 + 1.05 * rough;
    let room = mix(0.07, 0.2, smoothstep(-0.6, 0.9, ray.y + 0.4 * ray.z));
    return room
        + 1.25 * softbox(ray, vec3f(0.0, 0.6247, 0.7809), vec2f(0.95, 0.24), blur)
        + 3.1 * softbox(ray, vec3f(-0.2873, 0.0958, 0.9531), vec2f(0.06, 1.1), blur)
        + 2.5 * softbox(ray, vec3f(0.3987, 0.0598, 0.9151), vec2f(0.05, 1.1), blur)
        + 0.5 * softbox(ray, vec3f(0.0, 0.0, 1.0), vec2f(0.5, 0.45), blur);
}

fn ambient(normal: vec3f) -> f32 {
    return 0.035 + 0.4 * max(normal.z, 0.0) + 0.1 * max(normal.y, 0.0);
}

fn pool(world: vec3f) -> f32 {
    return (1.0 + 0.17 * world.y) * (0.86 + 0.18 / (1.0 + 0.5 * world.x * world.x));
}

fn fresnel(f0: f32, cosine: f32) -> f32 {
    let x = 1.0 - clamp(cosine, 0.0, 1.0);
    let x2 = x * x;
    return f0 + (1.0 - f0) * x2 * x2 * x;
}

fn case_distance(volume: Volume, world: vec3f) -> f32 {
    let q = abs(into_case(volume, world - volume.origin.xyz)) - half_size(volume);
    return (length(max(q, vec3f(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0)) * volume.origin.w;
}

fn case_shadow(volume: Volume, world: vec3f, ray: vec3f) -> f32 {
    let start = into_case(volume, world - volume.origin.xyz);
    let along = into_case(volume, ray);
    let inverse = 1.0 / (along + select(vec3f(-1e-5), vec3f(1e-5), along >= vec3f(0.0)));
    let near = -inverse * start - abs(inverse) * half_size(volume);
    let far = -inverse * start + abs(inverse) * half_size(volume);
    let enters = max(max(near.x, near.y), near.z);
    let leaves = min(min(far.x, far.y), far.z);
    let reach = max(enters, 0.0);
    return smoothstep(0.0, 0.1 + 0.35 * reach, leaves - reach) * exp(-reach * 0.9);
}

struct Surroundings {
    shadow: f32,
    open: f32,
}

fn surroundings(id: u32, world: vec3f, normal: vec3f) -> Surroundings {
    var out: Surroundings;
    out.shadow = 1.0;
    out.open = 1.0;
    let count = u32(stage.counts.x);
    for (var side = 0u; side < 2u; side++) {
        if ((side == 0u && id == 0u) || (side == 1u && id + 1u >= count)) {
            continue;
        }
        let other = volumes[id + side * 2u - 1u];
        out.shadow *= 1.0 - case_shadow(other, world, KEY) * other.lining.w;
        var closed = 0.0;
        var step = 0.022;
        var share = 0.42;
        for (var tap = 0; tap < 4; tap++) {
            let gap = max(case_distance(other, world + normal * step), 0.0);
            closed += share * clamp(1.0 - gap / step, 0.0, 1.0);
            step *= 2.4;
            share *= 0.72;
        }
        out.open *= 1.0 - clamp(closed, 0.0, 1.0) * other.lining.w;
    }
    return out;
}

struct Printed {
    color: vec3f,
    foil: f32,
    gloss: f32,
    slope: vec2f,
}

fn relief_at(part: u32, uv: vec2f, dx: vec2f, dy: vec2f) -> vec3f {
    switch part {
        case FRONT: { return sqrt(textureSampleGrad(front_relief, print_sampler, uv, dx, dy).rgb); }
        case SPINE: { return sqrt(textureSampleGrad(spine_relief, print_sampler, uv, dx, dy).rgb); }
        default: { return sqrt(textureSampleGrad(back_relief, print_sampler, uv, dx, dy).rgb); }
    }
}

fn color_at(part: u32, uv: vec2f, dx: vec2f, dy: vec2f) -> vec3f {
    switch part {
        case FRONT: { return textureSampleGrad(front_print, print_sampler, uv, dx, dy).rgb; }
        case SPINE: { return textureSampleGrad(spine_print, print_sampler, uv, dx, dy).rgb; }
        default: { return textureSampleGrad(back_print, print_sampler, uv, dx, dy).rgb; }
    }
}

fn printed(part: u32, uv: vec2f, dx: vec2f, dy: vec2f, size: vec2f) -> Printed {
    let foot = max(max(length(dx * size), length(dy * size)), 0.0007);
    let here = relief_at(part, uv, dx, dy);
    let right = relief_at(part, uv + vec2f(foot / size.x, 0.0), dx, dy).g;
    let under = relief_at(part, uv + vec2f(0.0, foot / size.y), dx, dy).g;
    var out: Printed;
    out.color = color_at(part, uv, dx * 0.8, dy * 0.8);
    out.foil = smoothstep(0.35, 0.65, here.r);
    out.gloss = here.b;
    out.slope = vec2f(right - here.g, under - here.g) * RELIEF_DEPTH / foot;
    return out;
}

struct Finish {
    albedo: vec3f,
    rough: f32,
    sheen: f32,
    coat: f32,
    coat_rough: f32,
    foil: f32,
}

fn lit(finish: Finish, normal: vec3f, smooth_normal: vec3f, view: vec3f, around: Surroundings, light: f32) -> vec3f {
    let open = around.open;
    let key = KEY_LIGHT * max(dot(normal, KEY), 0.0) * around.shadow;
    let fill = FILL_LIGHT * max(dot(normal, FILL), 0.0) * open;
    let diffuse = (key + fill + ambient(normal) * open * open) * light;
    let facing = max(dot(normal, view), 1e-3);
    let mirrored = reflect(-view, normal);
    let glint = studio(mirrored, finish.rough) * light;
    let shade = mix(open * open, 1.0, 0.12);
    let metal = finish.albedo * (0.24 + 1.02 * glint) * shade * mix(0.55, 1.0, around.shadow);
    let sheen = finish.sheen * pow(1.0 - facing, 3.0) * (0.6 * diffuse + 0.1 * open);
    let polish = fresnel(0.04, facing) * glint * (1.0 - finish.rough) * shade;
    let coat_facing = max(dot(smooth_normal, view), 1e-3);
    let coat = fresnel(0.045, coat_facing) * finish.coat * studio(reflect(-view, smooth_normal), finish.coat_rough) * shade * light;
    let cloth = finish.albedo * diffuse * (1.0 - 0.05 * finish.coat) + finish.albedo * sheen + vec3f(polish);
    return mix(cloth, metal, finish.foil) + vec3f(coat * (1.0 - finish.foil));
}

fn leaves(volume: Volume, along: f32, across: f32) -> f32 {
    let line = across / LEAF;
    let width = fwidth(line);
    let fine = 1.0 - smoothstep(0.35, 1.1, width);
    let leaf = floor(line);
    let within = abs(fract(line) - 0.5) * 2.0;
    let own = 0.86 + 0.14 * hash_unit(u32(leaf + 4096.0));
    let gathered = hash_unit(u32(floor(line / 9.0) + 8192.0));
    let folded = smoothstep(0.0, 0.22, abs(fract(line / 9.0) - 0.5) * 2.0);
    let ripple = 0.985 + 0.015 * sin(along * 90.0 + gathered * 40.0);
    return mix(0.9, own * mix(1.0, 0.7, smoothstep(0.7, 1.0, within)), fine)
        * (0.93 + 0.07 * gathered) * mix(1.0, mix(0.86, 1.0, folded), 1.0 - smoothstep(2.0, 6.0, width)) * ripple;
}

fn shaded(in: CaseOut) -> vec3f {
    let volume = volumes[in.ids.x];
    let part = in.ids.y;
    let view = normalize(frame.position.xyz - in.world);
    var normal = normalize(in.normal);
    if (dot(normal, view) < 0.0) {
        normal = -normal;
    }
    let dx = dpdx(in.uv);
    let dy = dpdy(in.uv);
    let around = surroundings(in.ids.x, in.world, normal);
    var place = around;
    place.open *= in.open;
    place.shadow *= mix(0.25, 1.0, in.open);
    let light = volume.lining.w * pool(in.world);
    var finish: Finish;
    finish.rough = 0.85;
    finish.coat_rough = 0.5;
    let pages = leaves(volume, in.uv.y, in.uv.x);
    if (part <= BACK) {
        let made = stuff(u32(volume.cloth.w + 0.5));
        let size = vec2f(select(BOARD, 2.0 * volume.right.w, part == SPINE), 1.0);
        let shown = select(volume.toward.w, volume.up.w, part == SPINE);
        let print = printed(part, in.uv, dx, dy, size);
        let right = normalize(select(select(volume.toward.xyz, volume.right.xyz, part == SPINE), -volume.toward.xyz, part == FRONT));
        let down = -normalize(volume.up.xyz);
        let case_uv = in.uv * size / made.tile;
        let woven = textureSampleGrad(cloth_map, cloth_sampler, case_uv, dx * size / made.tile, dy * size / made.tile);
        let broad = textureSampleGrad(cloth_map, cloth_sampler, case_uv * 0.137 + 0.31, dx, dy);
        let covered = print.foil * shown;
        let bump = made.bump * mix(1.0, 0.5, max(covered, print.gloss * 0.6 * shown));
        let slope = (woven.xy - 0.5) * 2.0 * bump + print.slope * shown;
        let rough_normal = normalize(normal - right * slope.x - down * slope.y);
        let relief_normal = normalize(normal - right * (print.slope.x * shown + (woven.x - 0.5) * 0.3 * made.bump) - down * (print.slope.y * shown + (woven.y - 0.5) * 0.3 * made.bump));
        let threads = 1.0 + made.tint * ((woven.a - 0.5) * 0.55 + (woven.b - 0.62) * 0.5) + 0.05 * (broad.a - 0.5) * step(0.05, made.tint);
        finish.albedo = mix(volume.cloth.rgb, print.color, shown) * mix(threads, 1.0, covered);
        finish.rough = mix(mix(made.rough, made.rough * 0.8, print.gloss * shown), 0.2 + 0.12 * made.bump, covered);
        finish.sheen = made.sheen;
        finish.coat = made.coat;
        finish.coat_rough = made.coat_rough;
        finish.foil = covered;
        let color = lit(finish, rough_normal, relief_normal, view, place, light);
        return color;
    }
    if (part == LINING) {
        finish.albedo = volume.lining.rgb;
    } else if (part <= FORE_EDGE) {
        finish.albedo = volume.edges.rgb * pages;
        finish.foil = volume.edges.w;
        finish.rough = mix(0.85, 0.34, volume.edges.w);
    } else {
        let turn = fract(in.uv.x * 130.0 + in.uv.y * 0.6);
        finish.albedo = select(volume.threads[0].rgb, volume.threads[1].rgb, turn > 0.5);
        finish.rough = 0.5;
    }
    return lit(finish, normal, normal, view, place, light);
}

@fragment
fn fs_linear(in: CaseOut) -> @location(0) vec4f {
    return vec4f(tone(shaded(in)), 1.0);
}

@fragment
fn fs_encoded(in: CaseOut) -> @location(0) vec4f {
    return vec4f(srgb_encode(tone(shaded(in))), 1.0);
}
