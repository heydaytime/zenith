struct Stage {
    view: vec4f,
    turn: vec4f,
    lens: vec4f,
    lamp: vec4f,
    ink: vec4f,
    shade: vec4f,
    mote: vec4f,
    glow: vec4f,
    torch: vec4f,
    dim: vec4f,
}

@group(1) @binding(0) var<uniform> stage: Stage;
