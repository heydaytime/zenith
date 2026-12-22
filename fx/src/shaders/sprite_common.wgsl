struct FxSprite {
    ramp: array<vec4f, 8>,
    info: vec4u,
    sizing: vec4f,
    coloring: vec4f,
    near_fade: vec4f,
    depth_fade: vec4f,
    splat: vec4f,
    resolve: vec4f,
}

struct FxProjection {
    clip: vec4f,
    radiance: vec3f,
    radius: f32,
    display: f32,
    sharpness: f32,
    visible: bool,
}

@group(1) @binding(0) var<uniform> sprite: FxSprite;
@group(2) @binding(0) var<storage, read> positions: array<vec4f>;
@group(2) @binding(1) var<storage, read> velocities: array<vec4f>;
@group(2) @binding(2) var<uniform> page: FxPage;

fn fx_ramp(coordinate: f32) -> vec3f {
    var previous = sprite.ramp[0];
    if (coordinate <= previous.w) {
        return previous.rgb;
    }
    for (var i = 1u; i < sprite.info.x; i++) {
        let next = sprite.ramp[i];
        if (coordinate <= next.w) {
            let t = (coordinate - previous.w) / max(next.w - previous.w, 1.0e-6);
            return mix(previous.rgb, next.rgb, t);
        }
        previous = next;
    }
    return previous.rgb;
}

fn fx_project(local: u32) -> FxProjection {
    let state = positions[local];
    let motion = velocities[local];
    var projection: FxProjection;
    projection.clip = frame.view_proj * vec4f(state.xyz, 1.0);
    let depth = projection.clip.w;
    let size = max(abs(motion.w), 0.05);
    let pixels_per_unit = frame.proj[1][1] * 0.5 * frame.viewport.y / max(depth, 1.0e-6);
    projection.radius = sprite.sizing.x * size * pixels_per_unit;
    projection.visible = depth > sprite.near_fade.x && projection.radius < sprite.resolve.w;
    let point_like = motion.w > 0.0 && motion.w < sprite.splat.w;
    projection.sharpness = select(0.0, smoothstep(sprite.resolve.x, sprite.resolve.y, projection.radius * size), point_like);
    let large = 1.0 - smoothstep(sprite.resolve.z, sprite.resolve.w, projection.radius);
    projection.display = clamp(projection.radius, sprite.sizing.y, max(sprite.sizing.z * size, sprite.sizing.y));
    let near = smoothstep(sprite.near_fade.x, sprite.near_fade.y, depth);
    let far = mix(1.0, sprite.depth_fade.z, smoothstep(sprite.depth_fade.x, sprite.depth_fade.y, depth));
    let coordinate = state.w * sprite.coloring.x + length(motion.xyz) * sprite.coloring.y + sprite.coloring.z;
    let absorbing = motion.w < 0.0;
    let sign = select(1.0, -sprite.splat.z, absorbing);
    let saturation = 1.0 / (1.0 + projection.radius * projection.radius * sprite.near_fade.z);
    let flux_scale = pow(size, sprite.coloring.w - 2.0) * saturation;
    projection.radiance = fx_ramp(coordinate) * (sprite.sizing.w * near * far * large * sign * flux_scale);
    return projection;
}
