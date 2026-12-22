use zenith_core::shader;

pub const ATMOSPHERE: &str = include_str!("shaders/atmosphere.wgsl");
pub const LUTS: &str = include_str!("shaders/luts.wgsl");
pub const AIR: &str = include_str!("shaders/air.wgsl");
pub const AIR_MARCH: &str = include_str!("shaders/air_march.wgsl");
pub const SKY: &str = include_str!("shaders/sky.wgsl");
pub const DAY: &str = include_str!("shaders/day.wgsl");
pub const PLANET: &str = include_str!("shaders/planet.wgsl");
pub const LIGHTS: &str = include_str!("shaders/lights.wgsl");
pub const GLARE: &str = include_str!("shaders/glare.wgsl");

pub const VT_GROUP: u32 = 3;

pub const LUT_PARTS: [&str; 6] = [
    shader::GLOBALS,
    shader::FULLSCREEN,
    shader::MATH,
    shader::COLOR,
    ATMOSPHERE,
    LUTS,
];

pub const AIR_PARTS: [&str; 7] = [
    shader::GLOBALS,
    shader::FULLSCREEN,
    shader::MATH,
    shader::COLOR,
    ATMOSPHERE,
    AIR,
    AIR_MARCH,
];

pub fn planet_parts(vt_chunk: &str) -> [&str; 12] {
    [
        shader::GLOBALS,
        shader::FULLSCREEN,
        shader::MATH,
        shader::COLOR,
        ATMOSPHERE,
        AIR,
        SKY,
        vt_chunk,
        DAY,
        PLANET,
        LIGHTS,
        GLARE,
    ]
}
