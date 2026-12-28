struct CameraUniform {
    view: mat4x4f,
    proj: mat4x4f,
    view_proj: mat4x4f,
    inv_view: mat4x4f,
    inv_proj: mat4x4f,
    inv_view_proj: mat4x4f,
    prev_view_proj: mat4x4f,
    unjittered_view_proj: mat4x4f,
    position: vec4f,
    viewport: vec4f,
    jitter: vec4f,
    time: vec4f,
}

@group(0) @binding(0) var<uniform> frame: CameraUniform;
@group(0) @binding(1) var linear_clamp: sampler;
@group(0) @binding(2) var linear_repeat: sampler;
@group(0) @binding(3) var nearest_clamp: sampler;
@group(0) @binding(4) var anisotropic_clamp: sampler;

fn texture_footprint() -> f32 {
    return select(1.0, frame.time.w, any(frame.jitter.xy != vec2f(0.0)));
}
