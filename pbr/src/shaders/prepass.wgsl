struct PrepassOut {
    @builtin(position) @invariant clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) tangent: vec4f,
    @location(3) uv: vec2f,
    @location(4) @interpolate(flat) instance: u32,
    @location(5) current: vec4f,
    @location(6) previous: vec4f,
    @location(7) color: vec4f,
    @location(8) local: vec3f,
}

struct PrepassTargets {
    @location(0) normal_roughness: vec4f,
    @location(1) velocity: vec4f,
    @location(2) albedo: vec4f,
}

@vertex
fn vs_prepass(vertex: MeshIn, @builtin(instance_index) slot: u32, @builtin(vertex_index) at: u32) -> PrepassOut {
    let index = visible[slot];
    let mesh = mesh_out(vertex, index);
    let previous_world = previous_model(index) * vec4f(previous_position(at, vertex.position), 1.0);
    var out: PrepassOut;
    out.clip = mesh.clip;
    out.world = mesh.world;
    out.normal = mesh.normal;
    out.tangent = mesh.tangent;
    out.uv = mesh.uv;
    out.instance = index;
    out.color = mesh.color;
    out.local = mesh.local;
    out.current = frame.unjittered_view_proj * vec4f(mesh.world, 1.0);
    out.previous = frame.prev_view_proj * previous_world;
    return out;
}

@fragment
fn fs_prepass(in: PrepassOut, @builtin(front_facing) front: bool) -> PrepassTargets {
    var mesh: MeshOut;
    mesh.clip = in.clip;
    mesh.world = in.world;
    mesh.normal = in.normal;
    mesh.tangent = in.tangent;
    mesh.uv = in.uv;
    mesh.instance = in.instance;
    mesh.color = in.color;
    mesh.local = in.local;
    let surface = material_surface(mesh, front);
    if (ALPHA_MASK && surface.base_color.a < surface.alpha_cutoff) {
        discard;
    }
    var out: PrepassTargets;
    out.normal_roughness = vec4f(normalize((frame.view * vec4f(surface.normal, 0.0)).xyz), surface.perceptual_roughness);
    let motion = in.current.xy / in.current.w - in.previous.xy / max(in.previous.w, 1e-6);
    out.velocity = vec4f(motion * vec2f(0.5, -0.5), 0.0, 1.0);
    out.albedo = vec4f(clamp(surface.base_color.rgb, vec3f(0.0), vec3f(1.0)), 1.0);
    return out;
}
