@group(3) @binding(0) var<uniform> cascade: mat4x4f;

struct ShadowOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) instance: u32,
    @location(2) alpha: f32,
}

@vertex
fn vs_shadow(
    @location(0) position: vec3f,
    @location(2) uv: vec2f,
    @location(4) color: vec4f,
    @builtin(instance_index) slot: u32,
) -> ShadowOut {
    let index = visible[slot];
    let model = instance_model(instances[index]);
    var out: ShadowOut;
    out.clip = cascade * (model * vec4f(position, 1.0));
    out.uv = uv;
    out.instance = index;
    out.alpha = color.a;
    return out;
}

@fragment
fn fs_shadow(in: ShadowOut) {
    if (ALPHA_MASK && material_coverage(in.uv, in.instance, in.alpha, in.clip.xy) < 0.0) {
        discard;
    }
}
