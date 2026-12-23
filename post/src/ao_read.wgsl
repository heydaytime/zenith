fn ambient_visibility(half_ao: texture_2d<f32>, position: vec4f) -> f32 {
    let distance = frame.position.w / position.z;
    let place = floor(position.xy) * 0.5;
    let f = fract(place);
    let corner = (floor(place) + 1.0) / vec2f(textureDimensions(half_ao));
    let visible = textureGather(0, half_ao, nearest_clamp, corner);
    let gaps = abs(textureGather(1, half_ao, nearest_clamp, corner) / distance - 1.0);
    let near = vec4f(1.0 - f.x, f.x, f.x, 1.0 - f.x) * vec4f(f.y, f.y, 1.0 - f.y, 1.0 - f.y);
    let weights = near * exp(gaps * -50.0);
    let total = dot(weights, vec4f(1.0));
    if (total > 1e-3) {
        return dot(visible, weights) / total;
    }
    let least = min(min(gaps.x, gaps.y), min(gaps.z, gaps.w));
    let closest = select(vec4f(0.0), vec4f(1.0), gaps <= vec4f(least));
    return dot(visible, closest) / dot(closest, vec4f(1.0));
}
