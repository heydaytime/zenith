fn motion_at(coord: vec2i, uv: vec2f, depth_value: f32) -> Motion {
    return camera_motion(uv, depth_value);
}
