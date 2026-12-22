use zenith_core::shader::{FULLSCREEN, GLOBALS, MATH};

pub const COMMON: &str = include_str!("shaders/common.wgsl");
pub const GEOMETRY: &str = include_str!("shaders/geometry.wgsl");
pub const LIT: &str = include_str!("shaders/lit.wgsl");
pub const ENV: &str = include_str!("shaders/env.wgsl");
pub const SHADOW: &str = include_str!("shaders/shadow.wgsl");
pub const MASK: &str = include_str!("shaders/mask.wgsl");

pub const GEOMETRY_PARTS: [&str; 4] = [GLOBALS, MATH, COMMON, GEOMETRY];
pub const LIT_PARTS: [&str; 6] = [GLOBALS, MATH, COMMON, GEOMETRY, SHADOW, LIT];
pub const MASK_PARTS: [&str; 6] = [GLOBALS, FULLSCREEN, MATH, COMMON, SHADOW, MASK];
pub const ENV_PARTS: [&str; 3] = [MATH, zenith_pbr::shaders::IBL, ENV];

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use zenith_core::shader::check_wgsl;

    #[test]
    fn every_magazine_shader_is_valid_wgsl() {
        check_wgsl("magazine.geometry", &GEOMETRY_PARTS).unwrap();
        check_wgsl("magazine.lit", &LIT_PARTS).unwrap();
        check_wgsl("magazine.env", &ENV_PARTS).unwrap();
        check_wgsl("magazine.mask", &MASK_PARTS).unwrap();
    }
}
