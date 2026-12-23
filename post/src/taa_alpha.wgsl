@group(1) @binding(5) var alpha_history: texture_2d<f32>;

struct ResolvedAlpha {
    @location(0) history: vec4f,
    @location(1) alpha: f32,
}

@fragment
fn resolve_alpha(in: FullscreenOut) -> ResolvedAlpha {
    let resolved = temporal(in);
    var out: ResolvedAlpha;
    if (resolved.empty) {
        out.history = vec4f(0.0, 0.0, 0.0, remember(Memory(params.history_cap, vec2f(0.0)), in.position.xy));
        out.alpha = 0.0;
        return out;
    }
    var alpha = resolved.alpha;
    if (resolved.reprojected) {
        let previous = textureSampleLevel(alpha_history, linear_clamp, resolved.history_uv, 0.0).r;
        alpha = mix(clamp(previous, resolved.alpha_lo, resolved.alpha_hi), alpha, resolved.blend);
    }
    out.history = resolved.history;
    out.alpha = alpha;
    return out;
}
