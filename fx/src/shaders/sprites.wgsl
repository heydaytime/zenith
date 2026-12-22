struct FxSpriteOut {
    @builtin(position) position: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) color: vec3f,
}

@group(2) @binding(3) var<storage, read> large: array<u32>;

fn fx_corner(corner: u32) -> vec2f {
    let x = select(0.0, select(-1.7320508, 1.7320508, corner == 2u), corner != 0u);
    return vec2f(x, select(-1.0, 2.0, corner == 0u));
}

@vertex
fn fx_sprite_vs(@builtin(vertex_index) vertex: u32) -> FxSpriteOut {
    let slot = vertex / 3u;
    let corner = fx_corner(vertex - slot * 3u);
    let projection = fx_project(large[slot]);
    let radius = projection.display;
    let coverage = projection.radius * projection.radius / (radius * radius);
    var out: FxSpriteOut;
    out.local = corner;
    out.color = projection.radiance * coverage;
    let offset = corner * radius * 2.0 * frame.viewport.zw * projection.clip.w;
    out.position = projection.clip + vec4f(offset, 0.0, 0.0);
    return out;
}

@fragment
fn fx_sprite_fs(in: FxSpriteOut) -> @location(0) vec4f {
    let falloff = max(1.0 - dot(in.local, in.local), 0.0);
    return vec4f(in.color * (falloff * falloff), 0.0);
}
