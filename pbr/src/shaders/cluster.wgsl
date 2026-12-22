@group(1) @binding(0) var<uniform> shading: Shading;
@group(1) @binding(1) var<storage, read> lights: array<Light>;
@group(1) @binding(2) var<storage, read_write> cluster_masks: array<u32>;

const LAST_SLICE_FAR: f32 = 1.0e5;

fn slice_distance(index: u32, slices: u32) -> f32 {
    let depth = shading.cluster_depth;
    return depth.z * pow(depth.w / depth.z, f32(index) / f32(slices));
}

fn corner_ray(ndc: vec2f) -> vec3f {
    let point = frame.inv_proj * vec4f(ndc, 1.0, 1.0);
    let ray = point.xyz / point.w;
    return ray / -ray.z;
}

@compute @workgroup_size(64)
fn build_clusters(@builtin(global_invocation_id) id: vec3u) {
    let grid = shading.grid;
    let total = grid.x * grid.y * grid.z * grid.w;
    if (id.x >= total) {
        return;
    }
    let cluster = id.x / grid.w;
    let word = id.x % grid.w;
    let x = cluster % grid.x;
    let y = (cluster / grid.x) % grid.y;
    let z = cluster / (grid.x * grid.y);
    let near = select(slice_distance(z, grid.z), 0.0, z == 0u);
    let far = select(slice_distance(z + 1u, grid.z), LAST_SLICE_FAR, z + 1u >= grid.z);
    let x0 = -1.0 + 2.0 * f32(x) / f32(grid.x);
    let x1 = -1.0 + 2.0 * f32(x + 1u) / f32(grid.x);
    let y0 = 1.0 - 2.0 * f32(y) / f32(grid.y);
    let y1 = 1.0 - 2.0 * f32(y + 1u) / f32(grid.y);
    var low = vec3f(3.4e38);
    var high = vec3f(-3.4e38);
    let rays = array<vec3f, 4>(
        corner_ray(vec2f(x0, y0)),
        corner_ray(vec2f(x1, y0)),
        corner_ray(vec2f(x0, y1)),
        corner_ray(vec2f(x1, y1)),
    );
    for (var corner = 0u; corner < 4u; corner++) {
        low = min(low, min(rays[corner] * near, rays[corner] * far));
        high = max(high, max(rays[corner] * near, rays[corner] * far));
    }
    var mask = 0u;
    let first = word * 32u;
    let count = min(shading.counts.x - min(first, shading.counts.x), 32u);
    for (var bit = 0u; bit < count; bit++) {
        let light = lights[first + bit];
        let center = (frame.view * vec4f(light.position, 1.0)).xyz;
        let closest = clamp(center, low, high);
        let offset = closest - center;
        if (dot(offset, offset) <= light.radius * light.radius) {
            mask |= 1u << bit;
        }
    }
    cluster_masks[id.x] = mask;
}
