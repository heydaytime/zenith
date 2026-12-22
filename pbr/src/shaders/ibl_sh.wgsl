@group(1) @binding(0) var source: texture_2d_array<f32>;
@group(1) @binding(1) var<storage, read_write> coefficients: array<vec4f, 9>;
@group(1) @binding(2) var<uniform> params: BakeParams;

const LANES: u32 = 64u;

var<workgroup> partial: array<array<vec4f, 9>, 64>;

fn sh_basis(d: vec3f) -> array<f32, 9> {
    return array<f32, 9>(
        0.282095,
        0.488603 * d.y,
        0.488603 * d.z,
        0.488603 * d.x,
        1.092548 * d.x * d.y,
        1.092548 * d.y * d.z,
        0.315392 * (3.0 * d.z * d.z - 1.0),
        1.092548 * d.x * d.z,
        0.546274 * (d.x * d.x - d.y * d.y),
    );
}

@compute @workgroup_size(64)
fn project(@builtin(local_invocation_index) lane: u32) {
    var sums: array<vec3f, 9>;
    var weight = 0.0;
    let size = params.face_size;
    let total = 6u * size * size;
    for (var texel = lane; texel < total; texel += LANES) {
        let face = texel / (size * size);
        let within = texel % (size * size);
        let pixel = vec2u(within % size, within / size);
        let uv = (vec2f(pixel) + 0.5) / f32(size);
        let st = uv * 2.0 - 1.0;
        let solid_angle = 4.0 / (f32(size * size) * pow(1.0 + dot(st, st), 1.5));
        let color = textureLoad(source, vec2i(pixel), i32(face), i32(params.mip)).rgb;
        let basis = sh_basis(cube_direction(face, uv));
        for (var k = 0u; k < 9u; k++) {
            sums[k] += color * basis[k] * solid_angle;
        }
        weight += solid_angle;
    }
    for (var k = 0u; k < 9u; k++) {
        partial[lane][k] = vec4f(sums[k], weight);
    }
    workgroupBarrier();
    if (lane < 9u) {
        var sum = vec3f(0.0);
        var total_weight = 0.0;
        for (var other = 0u; other < LANES; other++) {
            sum += partial[other][lane].rgb;
            total_weight += partial[other][lane].w;
        }
        let band = select(select(0.25, 2.0 / 3.0, lane < 4u), 1.0, lane == 0u);
        coefficients[lane] = vec4f(sum * (4.0 * PI / total_weight) * band, 0.0);
    }
}
