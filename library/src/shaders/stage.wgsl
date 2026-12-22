struct Stage {
    counts: vec4f,
}

struct Volume {
    right: vec4f,
    up: vec4f,
    toward: vec4f,
    origin: vec4f,
    cloth: vec4f,
    lining: vec4f,
    threads: array<vec4f, 2>,
    edges: vec4f,
}

@group(1) @binding(0) var<uniform> stage: Stage;
@group(1) @binding(1) var<storage, read> volumes: array<Volume>;

const HALF_HEIGHT: f32 = 0.5;
const HALF_BOARD: f32 = 0.375;

fn half_size(volume: Volume) -> vec3f {
    return vec3f(volume.right.w, HALF_HEIGHT, HALF_BOARD);
}

fn into_case(volume: Volume, point: vec3f) -> vec3f {
    let size = volume.origin.w;
    return vec3f(dot(point, volume.right.xyz), dot(point, volume.up.xyz), dot(point, volume.toward.xyz)) / (size * size);
}

fn tone(color: vec3f) -> vec3f {
    let knee = 0.72;
    let over = max(color - knee, vec3f(0.0));
    return min(color, vec3f(knee)) + (1.0 - knee) * (1.0 - exp(-over / (1.0 - knee)));
}
