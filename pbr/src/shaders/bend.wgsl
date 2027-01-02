struct Bend {
    rest: u32,
    out: u32,
    count: u32,
    step: f32,
    rows: array<vec4f, 12>,
}

const BEND_STRIDE: u32 = 13u;

@group(1) @binding(0) var<storage, read_write> vertices: array<u32>;
@group(1) @binding(1) var<storage, read_write> previous_positions: array<vec4f>;
@group(1) @binding(2) var<uniform> bend: Bend;

fn bend_row(row: u32) -> vec4f {
    return bend.rows[row];
}

fn bend_read(at: u32) -> vec3f {
    return vec3f(bitcast<f32>(vertices[at]), bitcast<f32>(vertices[at + 1u]), bitcast<f32>(vertices[at + 2u]));
}

fn bend_write(at: u32, value: vec3f) {
    vertices[at] = bitcast<u32>(value.x);
    vertices[at + 1u] = bitcast<u32>(value.y);
    vertices[at + 2u] = bitcast<u32>(value.z);
}

@compute @workgroup_size(64)
fn bend_vertices(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= bend.count) {
        return;
    }
    let source = (bend.rest + id.x) * BEND_STRIDE;
    let slot = bend.out + id.x;
    let out = slot * BEND_STRIDE;
    let p = bend_read(source);
    let n = bend_read(source + 3u);
    let level = select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), abs(n.x) > 0.7);
    let across = normalize(cross(level, n));
    let along = cross(n, across);
    let time = frame.time.x;
    let height = program_bend(p, n, time);
    let rise_across = program_bend(p + across * bend.step, n, time) - height;
    let rise_along = program_bend(p + along * bend.step, n, time) - height;
    let normal = normalize(n * bend.step - across * rise_across - along * rise_along);
    let position = p + n * height;
    let settled = previous_positions[slot].w > 0.0;
    previous_positions[slot] = vec4f(select(position, bend_read(out), settled), 1.0);
    bend_write(out, position);
    bend_write(out + 3u, normal);
    vertices[out + 6u] = vertices[source + 6u];
    vertices[out + 7u] = vertices[source + 7u];
    bend_write(out + 8u, p);
    vertices[out + 11u] = bitcast<u32>(2.0);
    vertices[out + 12u] = vertices[source + 12u];
}
