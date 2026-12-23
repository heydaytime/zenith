struct Motion {
    uv: vec2f,
    behind: bool,
}

fn camera_motion(uv: vec2f, depth_value: f32) -> Motion {
    let ndc = vec2f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let world = frame.inv_view_proj * vec4f(ndc, depth_value, 1.0);
    let previous = frame.prev_view_proj * world;
    if (previous.w <= 1e-6 * abs(world.w)) {
        return Motion(vec2f(0.0), true);
    }
    let previous_uv = vec2f(0.5) + previous.xy / previous.w * vec2f(0.5, -0.5);
    return Motion(uv - frame.jitter.xy * vec2f(0.5, -0.5) - previous_uv, false);
}
