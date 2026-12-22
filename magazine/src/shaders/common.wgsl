struct Scene {
    model: mat4x4f,
    previous_model: mat4x4f,
    normal_model: mat4x4f,
    shadow_view_proj: mat4x4f,
    key_position: vec4f,
    key_color: vec4f,
    key_axis: vec4f,
    fill: vec4f,
    kicker: vec4f,
    environment: vec4f,
    paper: vec4f,
    table: vec4f,
    shadow: vec4f,
    screen: vec4f,
}

struct Sheet {
    segments: array<vec4f, 8>,
    free: vec4f,
    root: vec4f,
    info: vec4f,
    look: vec4f,
}

struct SurfacePoint {
    position: vec3f,
    normal: vec3f,
    along: vec3f,
    across: vec3f,
}

@group(1) @binding(0) var<uniform> scene: Scene;
@group(1) @binding(1) var<storage, read> sheets: array<Sheet>;
@group(1) @binding(2) var<storage, read> previous_sheets: array<Sheet>;

const MAX_SEGMENTS: u32 = 4u;
const FACE_TOP: u32 = 0u;
const FACE_BOTTOM: u32 = 1u;
const FACE_FORE: u32 = 2u;
const FACE_HEAD: u32 = 3u;
const FACE_TAIL: u32 = 4u;
const KIND_FRONT: u32 = 0u;
const KIND_LEAF: u32 = 1u;
const KIND_BACK: u32 = 2u;
const KIND_SPINE: u32 = 3u;

fn sinc(x: f32) -> f32 {
    if (abs(x) < 1e-3) {
        return 1.0 - x * x / 6.0;
    }
    return sin(x) / x;
}

fn heading(angle: f32) -> vec2f {
    return vec2f(cos(angle), sin(angle));
}

fn segment_count(sheet: Sheet) -> u32 {
    return u32(sheet.info.y + 0.5);
}

fn arc_length(sheet: Sheet, param: f32) -> f32 {
    let hinge = sheet.free.x;
    if (param >= 1.0) {
        return hinge + clamp(param - 1.0, 0.0, 1.0) * max(sheet.free.y - hinge, 0.0);
    }
    let scaled = max(param, 0.0) * f32(MAX_SEGMENTS);
    let index = min(u32(floor(scaled)), MAX_SEGMENTS - 1u);
    if (index >= segment_count(sheet)) {
        return hinge;
    }
    let segment = sheet.segments[index * 2u];
    let end = min(segment.y, hinge);
    return segment.x + (scaled - f32(index)) * max(end - segment.x, 0.0);
}

fn section(sheet: Sheet, s_in: f32) -> vec3f {
    let s = clamp(s_in, 0.0, sheet.free.x);
    let last = max(segment_count(sheet), 1u) - 1u;
    var index = 0u;
    for (var candidate = 0u; candidate <= last; candidate++) {
        if (sheet.segments[candidate * 2u].x <= s) {
            index = candidate;
        }
    }
    let segment = sheet.segments[index * 2u];
    let origin = sheet.segments[index * 2u + 1u].xy;
    let local = max(s - segment.x, 0.0);
    let half = segment.z * local * 0.5;
    let position = origin + local * sinc(half) * heading(segment.w + half);
    return vec3f(position, segment.w + 2.0 * half);
}

fn sheet_point(sheet: Sheet, s_in: f32, y: f32) -> SurfacePoint {
    let s = clamp(s_in, 0.0, sheet.free.y);
    var point: SurfacePoint;
    if (s <= sheet.free.x) {
        let cut = section(sheet, s);
        let tangent = heading(cut.z);
        point.position = vec3f(cut.x, y, cut.y);
        point.normal = vec3f(-tangent.y, 0.0, tangent.x);
        point.along = vec3f(tangent.x, 0.0, tangent.y);
        point.across = vec3f(0.0, 1.0, 0.0);
        return point;
    }
    let a = s - sheet.free.x;
    let skew = sheet.root.z;
    let edge = sheet.root.w;
    let sin_skew = sin(skew);
    let cos_skew = cos(skew);
    let tangent = heading(sheet.free.z);
    let forward = vec3f(tangent.x, 0.0, tangent.y);
    let up = vec3f(-tangent.y, 0.0, tangent.x);
    let y_axis = vec3f(0.0, 1.0, 0.0);
    let bend_axis = cos_skew * forward + sin_skew * y_axis;
    let fold_axis = -sin_skew * forward + cos_skew * y_axis;
    let q = a * cos_skew + (y - edge) * sin_skew;
    let r = -a * sin_skew + (y - edge) * cos_skew;
    let base = vec3f(sheet.root.x, edge, sheet.root.y) + r * fold_axis;
    let bend = sheet.free.w;
    var bent = bend_axis;
    if (q > 0.0 && bend != 0.0) {
        let phi = bend * q;
        let half = sinc(phi * 0.5);
        point.position = base + q * sinc(phi) * bend_axis + q * 0.5 * phi * half * half * up;
        bent = cos(phi) * bend_axis + sin(phi) * up;
        point.normal = cos(phi) * up - sin(phi) * bend_axis;
    } else {
        point.position = base + q * bend_axis;
        point.normal = up;
    }
    point.along = -sin_skew * fold_axis + cos_skew * bent;
    point.across = cos_skew * fold_axis + sin_skew * bent;
    return point;
}

struct Placed {
    local: vec3f,
    normal: vec3f,
    s: f32,
}

fn place(sheet: Sheet, vertex: vec4f) -> Placed {
    let s = arc_length(sheet, vertex.x);
    let point = sheet_point(sheet, s, vertex.y);
    let half = sheet.info.x * 0.5;
    let face = u32(vertex.w + 0.5);
    var placed: Placed;
    placed.s = s;
    switch (face) {
        case 0u: {
            placed.local = point.position + point.normal * half;
            placed.normal = point.normal;
        }
        case 1u: {
            placed.local = point.position - point.normal * half;
            placed.normal = -point.normal;
        }
        case 2u: {
            placed.local = point.position + point.normal * half * vertex.z;
            placed.normal = normalize(point.along);
        }
        case 3u: {
            placed.local = point.position + point.normal * half * vertex.z;
            placed.normal = normalize(point.across);
        }
        default: {
            placed.local = point.position + point.normal * half * vertex.z;
            placed.normal = -normalize(point.across);
        }
    }
    return placed;
}

fn to_world(model: mat4x4f, local: vec3f) -> vec3f {
    return (model * vec4f(local, 1.0)).xyz;
}

fn to_world_normal(normal: vec3f) -> vec3f {
    return normalize((scene.normal_model * vec4f(normal, 0.0)).xyz);
}

fn mirror_y(position: vec3f) -> vec3f {
    return vec3f(position.x, -position.y, position.z);
}
