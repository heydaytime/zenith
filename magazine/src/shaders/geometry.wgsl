const TABLE_HALF: f32 = 40.0;

struct DepthOut {
    @builtin(position) @invariant clip: vec4f,
}

struct MotionOut {
    @builtin(position) @invariant clip: vec4f,
    @location(0) current: vec4f,
    @location(1) previous: vec4f,
    @location(2) @interpolate(flat) surface: f32,
}

struct SurfaceOut {
    @builtin(position) @invariant clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) edge: vec2f,
    @location(4) @interpolate(flat) ids: vec2u,
}

fn table_corner(index: u32) -> vec3f {
    let corner = vec2f(f32(index & 1u), f32((index >> 1u) & 1u)) * 2.0 - 1.0;
    return vec3f(corner.x * TABLE_HALF, 0.0, corner.y * TABLE_HALF);
}

fn table_index(vertex: u32) -> u32 {
    let order = array<u32, 6>(0u, 1u, 2u, 2u, 1u, 3u);
    return order[vertex % 6u];
}

fn printed_surface(sheet: u32, face: u32) -> f32 {
    return select(0.0, f32(1u + 2u * sheet + face), face <= FACE_BOTTOM);
}

@vertex
fn vs_shadow(@builtin(instance_index) sheet: u32, @location(0) vertex: vec4f) -> DepthOut {
    let placed = place(sheets[sheet], vertex);
    var out: DepthOut;
    out.clip = scene.shadow_view_proj * vec4f(to_world(scene.model, placed.local), 1.0);
    return out;
}

@vertex
fn vs_motion(@builtin(instance_index) sheet: u32, @location(0) vertex: vec4f) -> MotionOut {
    let current = place(sheets[sheet], vertex);
    let previous = place(previous_sheets[sheet], vertex);
    let world = to_world(scene.model, current.local);
    var out: MotionOut;
    out.clip = frame.view_proj * vec4f(world, 1.0);
    out.current = frame.unjittered_view_proj * vec4f(world, 1.0);
    out.previous = frame.prev_view_proj * vec4f(to_world(scene.previous_model, previous.local), 1.0);
    out.surface = printed_surface(sheet, u32(vertex.w + 0.5));
    return out;
}

@vertex
fn vs_table_motion(@builtin(vertex_index) vertex_index: u32) -> MotionOut {
    let world = table_corner(table_index(vertex_index));
    var out: MotionOut;
    out.clip = frame.view_proj * vec4f(world, 1.0);
    out.current = frame.unjittered_view_proj * vec4f(world, 1.0);
    out.previous = frame.prev_view_proj * vec4f(world, 1.0);
    out.surface = 0.0;
    return out;
}

@fragment
fn fs_motion(in: MotionOut) -> @location(0) vec4f {
    let current = in.current.xy / max(in.current.w, 1e-6);
    let previous = in.previous.xy / max(in.previous.w, 1e-6);
    return vec4f((current - previous) * vec2f(0.5, -0.5), in.surface, 1.0);
}

fn surface(sheet_index: u32, vertex: vec4f, reflected: bool) -> SurfaceOut {
    let sheet = sheets[sheet_index];
    let placed = place(sheet, vertex);
    let world = to_world(scene.model, placed.local);
    let face = u32(vertex.w + 0.5);
    let length = max(sheet.free.y, 1e-6);
    var u = placed.s / length;
    if (face == FACE_BOTTOM) {
        u = 1.0 - u;
    }
    if (scene.paper.w < 0.0) {
        u = 1.0 - u;
    }
    var out: SurfaceOut;
    var shown = world;
    if (reflected) {
        shown = mirror_y(world);
    }
    out.clip = frame.view_proj * vec4f(shown, 1.0);
    out.world = world;
    out.normal = to_world_normal(placed.normal);
    out.uv = vec2f(u, 0.5 - vertex.y);
    var along = placed.s / length;
    if (face == FACE_FORE) {
        along = 0.5 - vertex.y;
    }
    out.edge = vec2f(along, vertex.z * 0.5 + 0.5);
    out.ids = vec2u(sheet_index, face);
    return out;
}

@vertex
fn vs_surface(@builtin(instance_index) sheet: u32, @location(0) vertex: vec4f) -> SurfaceOut {
    return surface(sheet, vertex, false);
}

@vertex
fn vs_reflected(@builtin(instance_index) sheet: u32, @location(0) vertex: vec4f) -> SurfaceOut {
    return surface(sheet, vertex, true);
}

@fragment
fn fs_reflected_depth(in: SurfaceOut) {
    if (in.world.y < 0.0) {
        discard;
    }
}

@vertex
fn vs_table(@builtin(vertex_index) vertex_index: u32) -> SurfaceOut {
    let world = table_corner(table_index(vertex_index));
    var out: SurfaceOut;
    out.clip = frame.view_proj * vec4f(world, 1.0);
    out.world = world;
    out.normal = vec3f(0.0, 1.0, 0.0);
    out.uv = world.xz;
    out.edge = vec2f(0.0);
    out.ids = vec2u(0u, 0u);
    return out;
}
