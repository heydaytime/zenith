@group(1) @binding(5) var alpha_history: texture_2d<f32>;

struct ResolvedAlpha {
    @location(0) history: vec4f,
    @location(1) alpha: f32,
}

@fragment
fn resolve_alpha(in: FullscreenOut) -> ResolvedAlpha {
    let n = neighborhood(in);
    var out: ResolvedAlpha;
    if (n.alpha_hi <= 0.0 && n.box_hi.x <= 0.0) {
        out.history = vec4f(0.0, 0.0, 0.0, params.history_cap);
        out.alpha = 0.0;
        return out;
    }
    let resolved = temporal(in, n);
    var alpha = resolved.alpha;
    if (resolved.reprojected) {
        let previous = textureSampleLevel(alpha_history, linear_clamp, resolved.history_uv, 0.0).r;
        alpha = mix(clamp(previous, resolved.alpha_lo, resolved.alpha_hi), alpha, resolved.blend);
    }
    out.history = resolved.history;
    out.alpha = alpha;
    return out;
}
