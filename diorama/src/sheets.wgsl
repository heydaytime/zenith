struct Sheet {
    turn: vec4f,
    place: vec4f,
    at: vec4f,
    picture: vec4f,
    window: vec4f,
    mask: vec4f,
    bleed: vec4f,
    lifts: vec4f,
    light: vec4f,
}

@group(1) @binding(1) var<storage, read> sheets: array<Sheet>;
@group(2) @binding(0) var picture: texture_2d<f32>;
@group(2) @binding(1) var mask: texture_2d<f32>;
@group(2) @binding(2) var surface: texture_2d<f32>;

const GOLDEN_ANGLE: f32 = 2.39996322972865;
const SHADOW_TAPS: i32 = 12;
const BLUR_TAPS: i32 = 10;
const SHADOW_SPREAD: f32 = 0.85;
const SHARPER: f32 = 0.7;
const RIM_PIXELS: f32 = 1.4;
const IN_FOCUS: f32 = 0.25;
const SHINE: f32 = 0.55;
const SELF_LIT: vec2f = vec2f(0.93, 0.98);

struct SheetOut {
    @builtin(position) position: vec4f,
    @location(0) spot: vec2f,
    @location(1) inside: vec2f,
    @location(2) @interpolate(flat) index: u32,
    @location(3) there: vec2f,
}

fn project(point: vec2f, depth: f32) -> vec4f {
    let eye = stage.lens.y;
    let z = depth * stage.lens.x;
    let flat_point = (point - stage.view.zw) * (eye - z) / eye;
    let shifted = flat_point + z * stage.turn.zw;
    let turned = shifted + z * stage.turn.xy;
    let toward = z - dot(shifted, stage.turn.xy) + stage.lens.z;
    return vec4f(turned * stage.view.xy * vec2f(1.0, -1.0), 0.0, (eye - toward) / eye);
}

fn corner(index: u32) -> vec2f {
    return vec2f(f32((0x32u >> index) & 1u), f32((0x2cu >> index) & 1u));
}

fn to_group(sheet: Sheet, spot: vec2f) -> vec2f {
    return sheet.turn.xy * spot.x + sheet.turn.zw * spot.y + sheet.at.xy;
}

fn sheet_scale(sheet: Sheet) -> f32 {
    return max(sqrt(abs(sheet.turn.x * sheet.turn.w - sheet.turn.y * sheet.turn.z) * sheet.place.z * sheet.place.w), 0.0001);
}

fn placed(index: u32, vertex: u32, spread: f32, offset: vec2f, sink: f32) -> SheetOut {
    let sheet = sheets[index];
    let pad = spread / sheet_scale(sheet);
    let low = sheet.picture.xy - sheet.bleed.xy - pad;
    let high = sheet.picture.xy + sheet.picture.zw + sheet.bleed.zw + pad;
    let spot = mix(low, high, corner(vertex));
    let inside = to_group(sheet, spot);
    var out: SheetOut;
    out.there = inside * sheet.place.zw + sheet.place.xy;
    out.position = project(out.there + offset, sheet.at.z - sink);
    out.spot = spot;
    out.inside = inside;
    out.index = index;
    return out;
}

@vertex
fn vs_sheet(@builtin(vertex_index) vertex: u32, @builtin(instance_index) index: u32) -> SheetOut {
    return placed(index, vertex, 0.0, vec2f(0.0), 0.0);
}

@vertex
fn vs_shadow(@builtin(vertex_index) vertex: u32, @builtin(instance_index) index: u32) -> SheetOut {
    let sheet = sheets[index];
    let lift = sheet.lifts.x;
    let middle = to_group(sheet, sheet.picture.xy + 0.5 * sheet.picture.zw) * sheet.place.zw + sheet.place.xy;
    let away = middle - stage.torch.xy;
    let thrown = away / (length(away) + 0.5 * stage.torch.w);
    let fall = mix(stage.lamp.xy, thrown * 1.4, min(stage.dim.x, 1.0));
    return placed(index, vertex, lift * SHADOW_SPREAD, fall * lift, lift / stage.lens.x);
}

fn window_cover(sheet: Sheet, inside: vec2f) -> f32 {
    let soft = max(fwidth(inside), vec2f(0.0001));
    let low = clamp((inside - sheet.window.xy) / soft + 0.5, vec2f(0.0), vec2f(1.0));
    let high = clamp((sheet.window.zw - inside) / soft + 0.5, vec2f(0.0), vec2f(1.0));
    return low.x * low.y * high.x * high.y;
}

fn mask_cover(sheet: Sheet, inside: vec2f) -> f32 {
    let size = max(sheet.mask.zw, vec2f(0.0001));
    let cover = textureSample(mask, anisotropic_clamp, (inside - sheet.mask.xy) / size).a;
    return select(1.0, cover, sheet.mask.z > 0.0);
}

fn vogel(tap: i32, taps: i32, start: f32) -> vec2f {
    let angle = f32(tap) * GOLDEN_ANGLE + start;
    return sqrt((f32(tap) + 0.5) / f32(taps)) * vec2f(cos(angle), sin(angle));
}

fn torchlight(paint: vec4f, sheet: Sheet, uv: vec2f, there: vec2f, across: vec2f, down: vec2f) -> vec4f {
    let bare = paint.rgb / max(paint.a, 0.0001);
    let seen = textureSampleGrad(surface, anisotropic_clamp, uv, across, down);
    let shaped = seen.a * sheet.light.y;
    let lean = select(vec2f(0.0), (seen.rg / max(seen.a, 0.0001) * 2.0 - 1.0) * vec2f(shaped, -shaped), shaped > 0.0);
    let rough = select(1.0, seen.b / max(seen.a, 0.0001), shaped > 0.0);
    let facing = normalize(vec3f(lean, sqrt(max(1.0 - dot(lean, lean), 0.0)) + 0.02));
    let toward = vec3f(stage.torch.xy - there, stage.torch.z);
    let light = normalize(toward);
    let near = dot(toward.xy, toward.xy) / (stage.torch.w * stage.torch.w);
    let falls = stage.dim.x / ((1.0 + near) * (1.0 + near));
    let gloss = 1.0 - rough;
    let spark = pow(max(dot(facing, normalize(light + vec3f(0.0, 0.0, 1.0))), 0.0), exp2(3.0 + 6.0 * gloss)) * gloss * gloss * SHINE * pow(shaped, 4.0);
    let own = max(sheet.light.x, smoothstep(SELF_LIT.x, SELF_LIT.y, rough) * step(0.001, shaped));
    let bright = srgb_decode(bare);
    let lit = bright * (stage.dim.y + falls * max(dot(facing, light), 0.0)) + falls * spark;
    return vec4f(srgb_encode(mix(lit, bright, own)) * paint.a, paint.a);
}

@fragment
fn fs_sheet(in: SheetOut) -> @location(0) vec4f {
    let sheet = sheets[in.index];
    let uv = (in.spot - sheet.picture.xy) / sheet.picture.zw;
    let across = dpdx(uv) * SHARPER;
    let down = dpdy(uv) * SHARPER;
    let cover = window_cover(sheet, in.inside) * mask_cover(sheet, in.inside) * sheet.at.w;
    let scale = sheet_scale(sheet);
    let texels = vec2f(textureDimensions(picture)) / (sheet.picture.zw * scale);
    let soft = sheet.lifts.w + stage.lens.w * abs(sheet.at.z - IN_FOCUS);
    let reach = soft / (sheet.picture.zw * scale);
    let radius = soft * max(texels.x, texels.y);
    var paint = textureSampleGrad(picture, anisotropic_clamp, uv, across, down);
    if (radius > 0.75) {
        let level = max(log2(radius * 1.8 / sqrt(f32(BLUR_TAPS))), 0.0);
        paint = vec4f(0.0);
        for (var tap = 0; tap < BLUR_TAPS; tap++) {
            paint += textureSampleLevel(picture, linear_clamp, uv + vogel(tap, BLUR_TAPS, 0.0) * reach, level);
        }
        paint /= f32(BLUR_TAPS);
    }
    let bevel = sheet.lifts.z;
    if (bevel > 0.0) {
        let fall = normalize(stage.lamp.xy) * RIM_PIXELS / stage.lamp.z;
        let step = vec2f(
            sheet.turn.w * fall.x - sheet.turn.z * fall.y,
            sheet.turn.x * fall.y - sheet.turn.y * fall.x,
        ) / (scale * scale) / sheet.picture.zw;
        let level = max(log2(max(texels.x, texels.y) / stage.lamp.z), 0.0);
        let rim = textureSampleLevel(picture, linear_clamp, uv + step, level).a
            - textureSampleLevel(picture, linear_clamp, uv - step, level).a;
        paint = vec4f(mix(paint.rgb, vec3f(paint.a), max(rim, 0.0) * bevel) * (1.0 - max(-rim, 0.0) * bevel), paint.a);
    }
    return torchlight(paint, sheet, uv, in.there, across, down) * vec4f(vec3f(sheet.light.z), 1.0) * cover;
}

@fragment
fn fs_shadow(in: SheetOut) -> @location(0) vec4f {
    let sheet = sheets[in.index];
    let uv = (in.spot - sheet.picture.xy) / sheet.picture.zw;
    let cover = window_cover(sheet, in.inside) * mask_cover(sheet, in.inside) * sheet.at.w;
    let scale = sheet_scale(sheet);
    let spread = sheet.lifts.x * SHADOW_SPREAD;
    let reach = spread / (sheet.picture.zw * scale);
    let texels = vec2f(textureDimensions(picture)) / (sheet.picture.zw * scale);
    let level = max(log2(spread * max(texels.x, texels.y) * 2.0 / sqrt(f32(SHADOW_TAPS))), 0.0);
    let edge = vec4f(
        select(0.0, -1.0e6, sheet.bleed.x > 0.0),
        select(0.0, -1.0e6, sheet.bleed.y > 0.0),
        select(1.0, 1.0e6, sheet.bleed.z > 0.0),
        select(1.0, 1.0e6, sheet.bleed.w > 0.0),
    );
    var shade = 0.0;
    for (var tap = 0; tap < SHADOW_TAPS; tap++) {
        let at = uv + vogel(tap, SHADOW_TAPS, 0.6) * reach;
        let held = all(at >= edge.xy) && all(at <= edge.zw);
        shade += select(0.0, textureSampleLevel(picture, linear_clamp, at, level).a, held);
    }
    shade = shade / f32(SHADOW_TAPS) * cover * sheet.lifts.y;
    return vec4f(stage.ink.rgb * 0.3 * shade, shade);
}

@fragment
fn fs_wall(in: FullscreenOut) -> @location(0) vec4f {
    let ndc = vec2f(in.uv.x * 2.0 - 1.0, in.uv.y * 2.0 - 1.0);
    let point = ndc / stage.view.xy + stage.view.zw;
    let away = distance(point, stage.glow.xy) / max(stage.glow.z, 0.0001);
    let glow = select(0.0, 0.9 * (1.0 - clamp(away, 0.0, 1.0)), stage.glow.z > 0.0);
    let near = distance(point, stage.torch.xy) / stage.torch.w;
    let light = stage.dim.y + stage.dim.x / ((1.0 + near * near) * (1.0 + near * near));
    return vec4f(srgb_encode(srgb_decode(mix(stage.ink.rgb, stage.shade.rgb, glow)) * light), 1.0);
}
