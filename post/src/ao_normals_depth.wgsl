fn view_normal(pixel: vec2i, center: vec3f) -> vec3f {
    let left = position_at(pixel - vec2i(1, 0));
    let right = position_at(pixel + vec2i(1, 0));
    let up = position_at(pixel - vec2i(0, 1));
    let down = position_at(pixel + vec2i(0, 1));
    let dx = select(center - left, right - center, abs(right.z - center.z) < abs(center.z - left.z));
    let dy = select(center - up, down - center, abs(down.z - center.z) < abs(center.z - up.z));
    let normal = normalize(cross(dx, dy));
    return select(normal, -normal, dot(normal, center) > 0.0);
}
