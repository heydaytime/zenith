struct Instance {
    row0: vec4f,
    row1: vec4f,
    row2: vec4f,
    base_color: u32,
    emissive: u32,
    surface: u32,
    ids: u32,
}

struct Affine {
    row0: vec4f,
    row1: vec4f,
    row2: vec4f,
}

struct Material {
    base_color: vec4f,
    emissive: vec3f,
    emissive_strength: f32,
    metallic: f32,
    roughness: f32,
    normal_scale: f32,
    occlusion_strength: f32,
    alpha_cutoff: f32,
    flags: u32,
    coat: f32,
    coat_roughness: f32,
    program_row: u32,
    transmission: f32,
    ior: f32,
    thickness: f32,
    absorption: vec3f,
    reflectance: f32,
    coat_ior: f32,
    coat_darkening: f32,
    hit_program: u32,
    pad: u32,
}

const FLAG_NORMAL_MAP: u32 = 1u;
const FLAG_DITHERED: u32 = 8u;
const FLAG_PLAIN_VERTICES: u32 = 16u;
const FLAG_COAT_MAP: u32 = 32u;
const FLAG_BLENDED: u32 = 64u;

override ALPHA_MASK: bool = false;
override BY_NORMALS: bool = false;
override MIRRORED: bool = false;

@group(1) @binding(0) var<storage, read> instances: array<Instance>;
@group(1) @binding(1) var<storage, read> visible: array<u32>;
@group(1) @binding(2) var<storage, read> transforms: array<Affine>;
@group(1) @binding(3) var<storage, read> materials: array<Material>;
@group(1) @binding(4) var<storage, read> previous_instances: array<Instance>;
@group(1) @binding(5) var<storage, read> previous_positions: array<vec4f>;
@group(1) @binding(6) var<storage, read> program_rows: array<vec4f>;

fn affine_matrix(row0: vec4f, row1: vec4f, row2: vec4f) -> mat4x4f {
    return transpose(mat4x4f(row0, row1, row2, vec4f(0.0, 0.0, 0.0, 1.0)));
}

fn grouped_model(instance: Instance, group_index: u32) -> mat4x4f {
    let group = transforms[group_index];
    let local = affine_matrix(instance.row0, instance.row1, instance.row2);
    return affine_matrix(group.row0, group.row1, group.row2) * local;
}

fn instance_model(instance: Instance) -> mat4x4f {
    return grouped_model(instance, instance.ids >> 16u);
}

fn previous_model(index: u32) -> mat4x4f {
    let instance = previous_instances[index];
    return grouped_model(instance, (instance.ids >> 16u) + arrayLength(&transforms) / 2u);
}

fn instance_material(instance: Instance) -> u32 {
    return instance.ids & 0xffffu;
}

fn handedness(model: mat4x4f) -> f32 {
    return select(1.0, -1.0, dot(model[0].xyz, cross(model[1].xyz, model[2].xyz)) < 0.0);
}

fn normal_matrix(model: mat4x4f) -> mat3x3f {
    let c0 = model[0].xyz;
    let c1 = model[1].xyz;
    let c2 = model[2].xyz;
    return mat3x3f(cross(c1, c2), cross(c2, c0), cross(c0, c1)) * handedness(model);
}

struct MeshOut {
    @builtin(position) @invariant clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) tangent: vec4f,
    @location(3) uv: vec2f,
    @location(4) @interpolate(flat) instance: u32,
    @location(5) color: vec4f,
    @location(6) local: vec3f,
}

struct MeshIn {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) tangent: vec4f,
    @location(4) color: vec4f,
}

fn previous_position(vertex: u32, position: vec3f) -> vec3f {
    if (vertex < arrayLength(&previous_positions)) {
        return previous_positions[vertex].xyz;
    }
    return position;
}

fn mesh_out(vertex: MeshIn, index: u32) -> MeshOut {
    let model = instance_model(instances[index]);
    let world = (model * vec4f(vertex.position, 1.0)).xyz;
    var out: MeshOut;
    out.clip = frame.view_proj * vec4f(world, 1.0);
    out.world = world;
    out.normal = normal_matrix(model) * vertex.normal;
    out.tangent = vec4f((model * vec4f(vertex.tangent.xyz, 0.0)).xyz, vertex.tangent.w * handedness(model));
    out.uv = vertex.uv;
    out.instance = index;
    out.color = vertex.color;
    out.local = vertex.position;
    return out;
}

@vertex
fn vs_mesh(vertex: MeshIn, @builtin(instance_index) slot: u32) -> MeshOut {
    return mesh_out(vertex, visible[slot]);
}
