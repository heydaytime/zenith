use zenith_core::shader;

pub const COMMON: &str = include_str!("shaders/common.wgsl");
pub const NOISE: &str = include_str!("shaders/noise.wgsl");
pub const SIMULATE: &str = include_str!("shaders/simulate.wgsl");
pub const SPRITE_COMMON: &str = include_str!("shaders/sprite_common.wgsl");
pub const SPRITES: &str = include_str!("shaders/sprites.wgsl");
pub const ACCUMULATION: &str = include_str!("shaders/accumulation.wgsl");
pub const SPLAT: &str = include_str!("shaders/splat.wgsl");
pub const RESOLVE: &str = include_str!("shaders/resolve.wgsl");
pub const RESOLVE_TRAIL: &str = include_str!("shaders/resolve_trail.wgsl");

pub fn simulation_parts(shapes: &str) -> [&str; 6] {
    [
        shader::GLOBALS,
        shader::MATH,
        COMMON,
        NOISE,
        shapes,
        SIMULATE,
    ]
}

pub const SPRITE_PARTS: [&str; 4] = [shader::GLOBALS, COMMON, SPRITE_COMMON, SPRITES];

pub const SPLAT_PARTS: [&str; 6] = [
    shader::GLOBALS,
    shader::MATH,
    COMMON,
    SPRITE_COMMON,
    ACCUMULATION,
    SPLAT,
];

pub const RESOLVE_PARTS: [&str; 3] = [shader::GLOBALS, ACCUMULATION, RESOLVE];

pub const RESOLVE_TRAIL_PARTS: [&str; 4] = [shader::GLOBALS, ACCUMULATION, RESOLVE, RESOLVE_TRAIL];
