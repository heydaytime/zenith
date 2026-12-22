@group(1) @binding(0) var filtered_ao: texture_2d<f32>;
@group(1) @binding(1) var depth_source: texture_depth_2d;

@fragment
fn upsample(in: FullscreenOut) -> @location(0) vec4f {
    let pixel = vec2i(in.position.xy);
    let depth = textureLoad(depth_source, pixel, 0);
    if (depth <= 0.0) {
        return vec4f(1.0);
    }
    let distance = ao_distance(depth);
    let size = vec2i(ao.half_size);
    let half = (vec2f(pixel) + 0.5) * 0.5 - 0.5;
    let base = vec2i(floor(half));
    let f = half - floor(half);
    var sum = 0.0;
    var total = 0.0;
    var nearest = 1.0;
    var nearest_gap = 1e30;
    for (var i = 0; i < 4; i++) {
        let offset = vec2i(i & 1, i >> 1u);
        let tap = textureLoad(filtered_ao, clamp(base + offset, vec2i(0), size - 1), 0);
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
    let visibility = select(nearest, sum / total, total > 1e-3);
    return vec4f(visibility, visibility, visibility, 1.0);
}
