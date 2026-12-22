const AIR_RAYS: f32 = 128.0;
const AIR_AZIMUTHS: f32 = 128.0;

fn half_chord(miss_distance: f32, radius: f32) -> f32 {
    return sqrt(max((radius - miss_distance) * (radius + miss_distance), 0.0));
}

fn air_uv(miss_distance: f32, azimuth: f32, meets_ground: bool) -> vec2f {
    let bottom = bottom_radius();
    let ground = sqrt(half_chord(miss_distance, bottom) / bottom);
    let sky = sqrt(clamp((miss_distance - bottom) / (top_radius() - bottom), 0.0, 1.0));
    let ray = unit_to_texel(select(sky, ground, meets_ground), AIR_RAYS);
    return vec2f(
        0.5 * (ray + select(1.0, 0.0, meets_ground)),
        unit_to_texel(0.5 - 0.5 * azimuth, AIR_AZIMUTHS),
    );
}
