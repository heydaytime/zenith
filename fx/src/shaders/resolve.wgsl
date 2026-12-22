struct FxResolveOut {
    @builtin(position) position: vec4f,
    @location(0) level: f32,
}

@group(1) @binding(0) var<storage, read_write> accumulation: array<atomic<i32>>;
@group(1) @binding(1) var<uniform> splat: FxSplat;

@vertex
fn fx_resolve_vs(@builtin(vertex_index) index: u32, @builtin(instance_index) level: u32) -> FxResolveOut {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    var out: FxResolveOut;
    out.position = vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
    out.level = f32(level);
    return out;
}

fn fx_level(in: FxResolveOut) -> u32 {
    return u32(round(in.level));
}

fn fx_drain(in: FxResolveOut) -> vec3f {
    let level = fx_level(in);
    let base = fx_level_index(level, vec2u(in.position.xy));
    let fixed = vec3i(
        atomicExchange(&accumulation[base], 0),
        atomicExchange(&accumulation[base + 1u], 0),
        atomicExchange(&accumulation[base + 2u], 0),
    );
    return vec3f(fixed) * (splat.scale.y * splat.gain[level]);
}

@fragment
fn fx_resolve_fs(in: FxResolveOut) -> @location(0) vec4f {
    return vec4f(fx_drain(in), 0.0);
}
