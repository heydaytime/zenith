struct FloorOut {
    @builtin(position) position: vec4f,
    @location(0) at: vec2f,
    @location(1) @interpolate(flat) volume: u32,
}

const SPREAD: f32 = 0.34;

@vertex
fn vs_floor(@builtin(vertex_index) index: u32, @builtin(instance_index) id: u32) -> FloorOut {
    let volume = volumes[id];
    let corner = vec2f(f32(index % 2u), f32((28u >> index) & 1u)) * 2.0 - 1.0;
    let at = corner * (vec2f(volume.right.w, HALF_BOARD) + SPREAD);
    let across = normalize(vec3f(volume.right.x, 0.0, volume.right.z));
    let deep = vec3f(-across.z, 0.0, across.x);
    let size = volume.origin.w;
    var world = vec3f(volume.origin.x, -HALF_HEIGHT, volume.origin.z) + (across * at.x + deep * at.y) * size;
    var out: FloorOut;
    out.position = frame.view_proj * vec4f(world, 1.0);
    out.at = at;
    out.volume = id;
    return out;
}

fn shade_at(in: FloorOut) -> f32 {
    let volume = volumes[in.volume];
    let lift = max(volume.origin.y - HALF_HEIGHT * volume.origin.w + HALF_HEIGHT, 0.0);
    let half = vec2f(volume.right.w, HALF_BOARD) - 0.012;
    let gap = abs(in.at) - half;
    let away = length(max(gap, vec2f(0.0))) + min(max(gap.x, gap.y), 0.0);
    let near = exp(-max(away, 0.0) * 42.0) * exp(-lift * 26.0);
    let wide = exp(-max(away, 0.0) * 8.0) * exp(-lift * 5.0);
    let fade = smoothstep(SPREAD, SPREAD * 0.45, away);
    return (0.62 * near + 0.42 * wide) * fade * stage.counts.w * volume.lining.w;
}

@fragment
fn fs_floor(in: FloorOut) -> @location(0) vec4f {
    return vec4f(0.0, 0.0, 0.0, shade_at(in) * mix(1.0, 0.62, stage.counts.z));
}
