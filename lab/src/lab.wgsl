struct Sphere {
    center: vec3f,
    radius: f32,
    albedo: vec3f,
    roughness: f32,
    emissive: vec3f,
    metallic: f32,
}

struct Light {
    position: vec3f,
    radius: f32,
    color: vec3f,
    pad: f32,
}

struct Lights {
    items: array<Light, 4>,
    sky: vec4f,
    horizon: vec4f,
    moon_direction: vec4f,
    moon_color: vec4f,
    counts: vec4u,
    grid: vec4f,
    occluders: vec4f,
}

struct Prop {
    center: vec3f,
    yaw: f32,
    half_extent: vec3f,
    pad: f32,
    albedo: vec3f,
    roughness: f32,
    emissive: vec3f,
    metallic: f32,
}

@group(1) @binding(0) var<storage, read> spheres: array<Sphere>;
@group(1) @binding(1) var<uniform> lights: Lights;
@group(1) @binding(2) var<storage, read> previous_centers: array<vec4f>;
@group(1) @binding(3) var<storage, read> props: array<Prop>;
@group(1) @binding(4) var<storage, read> bulbs: array<Sphere>;
@group(2) @binding(0) var screen_ao: texture_2d<f32>;

struct SurfaceOut {
    @builtin(position) @invariant clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) @interpolate(flat) instance: u32,
}

@vertex
fn vs_sphere(
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @builtin(instance_index) instance: u32,
) -> SurfaceOut {
    let sphere = spheres[instance];
    let world = sphere.center + position * sphere.radius;
    var out: SurfaceOut;
    out.clip = frame.view_proj * vec4f(world, 1.0);
    out.world = world;
    out.normal = normal;
    out.instance = instance;
    return out;
}

@vertex
fn vs_ground(@location(0) position: vec3f) -> SurfaceOut {
    var out: SurfaceOut;
    out.clip = frame.view_proj * vec4f(position, 1.0);
    out.world = position;
    out.normal = vec3f(0.0, 1.0, 0.0);
    out.instance = 0xffffffffu;
    return out;
}

fn sphere_at(index: u32) -> Sphere {
    return Sphere(
        spheres[index].center,
        spheres[index].radius,
        spheres[index].albedo,
        spheres[index].roughness,
        spheres[index].emissive,
        spheres[index].metallic,
    );
}

fn sphere_shadow(origin: vec3f, direction: vec3f, max_distance: f32, sphere: Sphere) -> f32 {
    let oc = origin - sphere.center;
    let b = dot(oc, direction);
    let c = dot(oc, oc) - sphere.radius * sphere.radius;
    let h = b * b - c;
    let d = sqrt(max(0.0, sphere.radius * sphere.radius - h)) - sphere.radius;
    let t = -b - sqrt(max(h, 0.0));
    if (t <= 0.0 || t >= max_distance) {
        return 1.0;
    }
    return smoothstep(0.0, 1.0, 6.0 * d / t);
}

fn sphere_occlusion(position: vec3f, normal: vec3f, sphere: Sphere) -> f32 {
    let offset = sphere.center - position;
    let distance = length(offset);
    let facing = dot(normal, offset / distance);
    let ratio = distance / sphere.radius;
    return clamp(facing, 0.0, 1.0) / (ratio * ratio);
}

fn ggx_distribution(n_dot_h: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

fn smith_visibility(n_dot_v: f32, n_dot_l: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let gv = n_dot_l * sqrt(n_dot_v * n_dot_v * (1.0 - a2) + a2);
    let gl = n_dot_v * sqrt(n_dot_l * n_dot_l * (1.0 - a2) + a2);
    return 0.5 / max(gv + gl, 1e-5);
}

fn fresnel(f0: vec3f, cosine: f32) -> vec3f {
    return f0 + (vec3f(1.0) - f0) * pow(1.0 - cosine, 5.0);
}

struct Material {
    albedo: vec3f,
    roughness: f32,
    metallic: f32,
}

fn brdf(n: vec3f, v: vec3f, l: vec3f, material: Material) -> vec3f {
    let h = normalize(v + l);
    let n_dot_l = max(dot(n, l), 0.0);
    let n_dot_v = max(dot(n, v), 1e-4);
    let n_dot_h = max(dot(n, h), 0.0);
    let alpha = max(material.roughness * material.roughness, 0.002);
    let f0 = mix(vec3f(0.04), material.albedo, material.metallic);
    let f = fresnel(f0, max(dot(h, v), 0.0));
    let specular = f * ggx_distribution(n_dot_h, alpha) * smith_visibility(n_dot_v, n_dot_l, alpha);
    let diffuse = (vec3f(1.0) - f) * (1.0 - material.metallic) * material.albedo / PI;
    return (diffuse + specular) * n_dot_l;
}

fn occlusion(position: vec3f, normal: vec3f, skip: u32) -> f32 {
    var occluded = 0.0;
    for (var i = 0u; i < lights.counts.x; i++) {
        if (i != skip) {
            occluded += sphere_occlusion(position, normal, sphere_at(i));
        }
    }
    let ground = select(0.0, clamp(-normal.y, 0.0, 1.0) * 0.6, skip != 0xffffffffu);
    return clamp(1.0 - occluded - ground, 0.0, 1.0);
}

const PENUMBRA_SLOPE: f32 = 1.0 / 6.0;

fn clip_slab(range: vec2f, height: f32, slope: f32, limit: f32, side: f32) -> vec2f {
    let a = side * slope;
    let c = side * (height - limit);
    if (a > 0.0) {
        return vec2f(range.x, min(range.y, -c / a));
    }
    if (a < 0.0) {
        return vec2f(max(range.x, -c / a), range.y);
    }
    return select(range, vec2f(1.0, 0.0), c >= 0.0);
}

fn shadow(position: vec3f, direction: vec3f, max_distance: f32, skip: u32) -> f32 {
    let bounds = lights.occluders;
    var span = vec2f(0.0, max_distance);
    span = clip_slab(span, position.y, direction.y - PENUMBRA_SLOPE, bounds.y, 1.0);
    span = clip_slab(span, position.y, direction.y + PENUMBRA_SLOPE, bounds.x, -1.0);
    if (span.x >= span.y) {
        return 1.0;
    }
    let reach = bounds.z + span.y * PENUMBRA_SLOPE + 1e-3;
    let origin = lights.grid.xy;
    let spacing = lights.grid.z;
    let columns = f32(lights.counts.z);
    let rows = f32(lights.counts.w);
    let z_ends = position.z + direction.z * span;
    let first_row = max(ceil((min(z_ends.x, z_ends.y) - reach - origin.y) / spacing), 0.0);
    let last_row = min(floor((max(z_ends.x, z_ends.y) + reach - origin.y) / spacing), rows - 1.0);
    var visible = 1.0;
    for (var row = first_row; row <= last_row; row += 1.0) {
        let z = origin.y + row * spacing - position.z;
        var along = span;
        if (direction.z != 0.0) {
            let crossing = (vec2f(z - reach, z + reach)) / direction.z;
            along = vec2f(max(span.x, min(crossing.x, crossing.y)), min(span.y, max(crossing.x, crossing.y)));
        }
        let x_ends = position.x + direction.x * along;
        let first_column = max(ceil((min(x_ends.x, x_ends.y) - reach - origin.x) / spacing), 0.0);
        let last_column = min(floor((max(x_ends.x, x_ends.y) + reach - origin.x) / spacing), columns - 1.0);
        for (var column = first_column; column <= last_column; column += 1.0) {
            let i = u32(row * columns + column);
            if (i != skip) {
                visible = min(visible, sphere_shadow(position, direction, max_distance, sphere_at(i)));
            }
        }
    }
    return visible;
}

fn environment(direction: vec3f, roughness: f32) -> vec3f {
    let up = direction.y;
    let sky = mix(lights.horizon.rgb, lights.sky.rgb, smoothstep(-0.05, 0.7, up));
    let below = lights.horizon.rgb * 0.8;
    let band = vec3f(0.42, 0.4, 0.38) * smoothstep(0.02, 0.18, up) * (1.0 - smoothstep(0.35, 0.6, up));
    var color = select(below, sky + band * mix(1.0, 0.5, roughness), up > 0.0);
    let sharpness = mix(900.0, 6.0, roughness * roughness);
    let energy = (sharpness + 2.0) / 2.0;
    let key = normalize(vec3f(0.35, 0.75, 0.55));
    let fill = normalize(vec3f(-0.8, 0.35, -0.3));
    color += vec3f(1.0, 0.92, 0.8) * 0.9 * pow(max(dot(direction, key), 0.0), sharpness) * min(energy, 60.0) / 60.0 * 8.0;
    color += vec3f(0.5, 0.65, 1.0) * 0.4 * pow(max(dot(direction, fill), 0.0), sharpness) * min(energy, 60.0) / 60.0 * 8.0;
    return color;
}

fn shade(position: vec3f, n: vec3f, material: Material, skip: u32, ambient_visibility: f32) -> vec3f {
    let v = normalize(frame.position.xyz - position);
    var color = vec3f(0.0);
    for (var i = 0u; i < 4u; i++) {
        let light = lights.items[i];
        let to_light = light.position - position;
        let distance = length(to_light);
        let l = to_light / distance;
        let falloff = 1.0 / (distance * distance + light.radius * light.radius);
        let visible = shadow(position + n * 0.002, l, distance, skip);
        color += brdf(n, v, l, material) * light.color * falloff * visible;
    }
    let moon = lights.moon_direction.xyz;
    let moon_visible = shadow(position + n * 0.002, moon, 1000.0, skip);
    color += brdf(n, v, moon, material) * lights.moon_color.rgb * moon_visible;
    let ao = occlusion(position, n, skip) * ambient_visibility;
    let n_dot_v = max(dot(n, v), 1e-4);
    let f0 = mix(vec3f(0.04), material.albedo, material.metallic);
    let fresnel_term = f0 + (max(vec3f(1.0 - material.roughness), f0) - f0) * pow(1.0 - n_dot_v, 5.0);
    let irradiance = environment(n, 1.0);
    let ambient_diffuse = material.albedo * (1.0 - material.metallic) * irradiance * (vec3f(1.0) - fresnel_term);
    let reflected = reflect(-v, n);
    let reflection_visible = mix(shadow(position + n * 0.002, reflected, 1000.0, skip), 1.0, material.roughness);
    let ambient_specular = environment(reflected, material.roughness) * fresnel_term * reflection_visible;
    return color + (ambient_diffuse + ambient_specular) * ao;
}

fn fog(color: vec3f, position: vec3f) -> vec3f {
    let distance = length(position - frame.position.xyz);
    let amount = 1.0 - exp(-max(distance - 8.0, 0.0) * 0.045);
    return mix(color, lights.horizon.rgb * 0.6, amount);
}

@fragment
fn fs_sphere(in: SurfaceOut) -> @location(0) vec4f {
    let sphere = spheres[in.instance];
    let n = normalize(in.normal);
    let material = Material(sphere.albedo, sphere.roughness, sphere.metallic);
    var color = sphere.emissive;
    if (in.instance < lights.counts.x) {
        color += shade(in.world, n, material, in.instance, 1.0);
    }
    return vec4f(fog(color, in.world), 1.0);
}

fn grid_line(coordinate: vec2f, width: f32) -> f32 {
    let derivative = fwidth(coordinate);
    let distance = abs(fract(coordinate - 0.5) - 0.5) / derivative;
    let line = 1.0 - min(min(distance.x, distance.y) / width, 1.0);
    return line * clamp(1.0 - max(derivative.x, derivative.y) * 3.0, 0.0, 1.0);
}

fn ground_color(in: SurfaceOut, ambient_visibility: f32) -> vec4f {
    let minor = grid_line(in.world.xz * 2.0, 1.0);
    let major = grid_line(in.world.xz * 0.5, 1.5);
    let base = vec3f(0.045, 0.047, 0.052);
    let albedo = base + vec3f(0.05, 0.055, 0.065) * max(minor * 0.35, major);
    let material = Material(albedo, 0.42, 0.0);
    let color = shade(in.world, vec3f(0.0, 1.0, 0.0), material, 0xffffffffu, ambient_visibility);
    return vec4f(fog(color, in.world), 1.0);
}

@fragment
fn fs_ground(in: SurfaceOut) -> @location(0) vec4f {
    return ground_color(in, 1.0);
}

@fragment
fn fs_sky(in: FullscreenOut) -> @location(0) vec4f {
    let ndc = vec2f(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let far = frame.inv_view_proj * vec4f(ndc, 1e-6, 1.0);
    let direction = normalize(far.xyz / far.w - frame.position.xyz);
    let up = clamp(direction.y, -1.0, 1.0);
    let sky = mix(lights.horizon.rgb * 0.6, lights.sky.rgb * 0.45, smoothstep(0.0, 0.6, up));
    return vec4f(sky, 1.0);
}

fn ambient_at(position: vec4f) -> f32 {
    let last = vec2i(textureDimensions(screen_ao)) - 1;
    return textureLoad(screen_ao, min(vec2i(position.xy), last), 0).r;
}

@fragment
fn fs_sphere_lit(in: SurfaceOut) -> @location(0) vec4f {
    let sphere = spheres[in.instance];
    let n = normalize(in.normal);
    let material = Material(sphere.albedo, sphere.roughness, sphere.metallic);
    var color = sphere.emissive;
    if (in.instance < lights.counts.x) {
        color += shade(in.world, n, material, in.instance, ambient_at(in.clip));
    }
    return vec4f(fog(color, in.world), 1.0);
}

@fragment
fn fs_ground_lit(in: SurfaceOut) -> @location(0) vec4f {
    return ground_color(in, ambient_at(in.clip));
}

fn rotate_yaw(v: vec3f, yaw: f32) -> vec3f {
    let c = cos(yaw);
    let s = sin(yaw);
    return vec3f(c * v.x + s * v.z, v.y, -s * v.x + c * v.z);
}

@vertex
fn vs_prop(
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @builtin(instance_index) instance: u32,
) -> SurfaceOut {
    let prop = props[instance];
    let world = prop.center + rotate_yaw(position * prop.half_extent, prop.yaw);
    var out: SurfaceOut;
    out.clip = frame.view_proj * vec4f(world, 1.0);
    out.world = world;
    out.normal = rotate_yaw(normal, prop.yaw);
    out.instance = instance;
    return out;
}

@fragment
fn fs_prop_lit(in: SurfaceOut) -> @location(0) vec4f {
    let prop = props[in.instance];
    let material = Material(prop.albedo, prop.roughness, prop.metallic);
    let color = prop.emissive + shade(in.world, normalize(in.normal), material, 0xffffffffu, ambient_at(in.clip));
    return vec4f(fog(color, in.world), 1.0);
}

@vertex
fn vs_bulb(@location(0) position: vec3f, @builtin(instance_index) instance: u32) -> SurfaceOut {
    let bulb = bulbs[instance];
    let world = bulb.center + position * bulb.radius;
    var out: SurfaceOut;
    out.clip = frame.view_proj * vec4f(world, 1.0);
    out.world = world;
    out.normal = position;
    out.instance = instance;
    return out;
}

@fragment
fn fs_bulb(in: SurfaceOut) -> @location(0) vec4f {
    return vec4f(fog(bulbs[in.instance].emissive, in.world), 1.0);
}

fn screen_motion(world: vec3f, previous_world: vec3f) -> vec4f {
    let current = frame.unjittered_view_proj * vec4f(world, 1.0);
    let previous = frame.prev_view_proj * vec4f(previous_world, 1.0);
    let delta = current.xy / current.w - previous.xy / previous.w;
    return vec4f(delta * vec2f(0.5, -0.5), 0.0, 1.0);
}

@fragment
fn fs_motion_sphere(in: SurfaceOut) -> @location(0) vec4f {
    let moved = spheres[in.instance].center - previous_centers[in.instance].xyz;
    return screen_motion(in.world, in.world - moved);
}

@fragment
fn fs_motion_static(in: SurfaceOut) -> @location(0) vec4f {
    return screen_motion(in.world, in.world);
}
