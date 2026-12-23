fn motion_at(coord: vec2i, uv: vec2f, depth_value: f32) -> Motion {
    if (depth_value > 0.0) {
        return Motion(textureLoad(velocity, coord, 0).xy, false);
    }
    return camera_motion(uv, depth_value);
}
