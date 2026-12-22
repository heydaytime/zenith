use zenith_core::shader::{COLOR, FULLSCREEN, GLOBALS, MATH};

pub const COMMON: &str = include_str!("shaders/common.wgsl");
pub const MATERIAL: &str = include_str!("shaders/material.wgsl");
pub const BRDF: &str = include_str!("shaders/brdf.wgsl");
pub const SHADING: &str = include_str!("shaders/shading.wgsl");
pub const FORWARD: &str = include_str!("shaders/forward.wgsl");
pub const PREPASS: &str = include_str!("shaders/prepass.wgsl");
pub const REFLECT: &str = include_str!("shaders/reflect.wgsl");
pub const SHADOW: &str = include_str!("shaders/shadow.wgsl");
pub const CLUSTER: &str = include_str!("shaders/cluster.wgsl");
pub const IBL: &str = include_str!("shaders/ibl.wgsl");
pub const IBL_CONVERT: &str = include_str!("shaders/ibl_convert.wgsl");
pub const IBL_DOWNSAMPLE: &str = include_str!("shaders/ibl_downsample.wgsl");
pub const IBL_PREFILTER: &str = include_str!("shaders/ibl_prefilter.wgsl");
pub const IBL_SH: &str = include_str!("shaders/ibl_sh.wgsl");
pub const IBL_DFG: &str = include_str!("shaders/ibl_dfg.wgsl");

pub const FORWARD_PARTS: [&str; 9] = [
    GLOBALS, FULLSCREEN, MATH, COLOR, COMMON, MATERIAL, BRDF, SHADING, FORWARD,
];
pub const PREPASS_PARTS: [&str; 6] = [GLOBALS, MATH, COLOR, COMMON, MATERIAL, PREPASS];
pub const SHADOW_PARTS: [&str; 5] = [GLOBALS, COLOR, COMMON, MATERIAL, SHADOW];
pub const REFLECT_PARTS: [&str; 5] = [GLOBALS, FULLSCREEN, MATH, SHADING, REFLECT];
pub const CLUSTER_PARTS: [&str; 3] = [GLOBALS, SHADING, CLUSTER];

pub fn ibl_parts(kernel: &'static str) -> [&'static str; 4] {
    [GLOBALS, MATH, IBL, kernel]
}

pub const IBL_KERNELS: [(&str, &str); 5] = [
    ("pbr.ibl.convert", IBL_CONVERT),
    ("pbr.ibl.downsample", IBL_DOWNSAMPLE),
    ("pbr.ibl.prefilter", IBL_PREFILTER),
    ("pbr.ibl.sh", IBL_SH),
    ("pbr.ibl.dfg", IBL_DFG),
];

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use zenith_core::shader::check_wgsl;

    #[test]
    fn every_pbr_composition_is_valid_wgsl() {
        check_wgsl("pbr.forward", &FORWARD_PARTS).unwrap();
        check_wgsl("pbr.prepass", &PREPASS_PARTS).unwrap();
        check_wgsl("pbr.shadow", &SHADOW_PARTS).unwrap();
        check_wgsl("pbr.cluster", &CLUSTER_PARTS).unwrap();
        check_wgsl("pbr.reflect", &REFLECT_PARTS).unwrap();
        for (label, kernel) in IBL_KERNELS {
            check_wgsl(label, &ibl_parts(kernel)).unwrap();
        }
    }
}
