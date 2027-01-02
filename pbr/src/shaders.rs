use zenith_core::shader::{COLOR, FULLSCREEN, GLOBALS, MATH};

pub const COMMON: &str = include_str!("shaders/common.wgsl");
pub const MATERIAL: &str = include_str!("shaders/material.wgsl");
pub const BRDF: &str = include_str!("shaders/brdf.wgsl");
pub const SHADING: &str = include_str!("shaders/shading.wgsl");
pub const LAMPS: &str = include_str!("shaders/lamps.wgsl");
pub const UNTRACED: &str = include_str!("shaders/untraced.wgsl");
#[cfg(not(target_arch = "wasm32"))]
pub const TRACED: &str = include_str!("shaders/traced.wgsl");
#[cfg(not(target_arch = "wasm32"))]
pub const BOUNCE: &str = include_str!("shaders/bounce.wgsl");
#[cfg(not(target_arch = "wasm32"))]
pub const UNBOUNCED: &str = "const BOUNCED: bool = false;";
#[cfg(not(target_arch = "wasm32"))]
pub const RAYS: &str = "enable wgpu_ray_query;\nenable wgpu_binding_array;";
pub const FORWARD: &str = include_str!("shaders/forward.wgsl");
pub const PREPASS: &str = include_str!("shaders/prepass.wgsl");
pub const REFLECT: &str = include_str!("shaders/reflect.wgsl");
pub const SHADOW: &str = include_str!("shaders/shadow.wgsl");
pub const MORPH: &str = include_str!("shaders/morph.wgsl");
pub const SKIN: &str = include_str!("shaders/skin.wgsl");
pub const BEND: &str = include_str!("shaders/bend.wgsl");
pub const CLUSTER: &str = include_str!("shaders/cluster.wgsl");
pub const IBL: &str = include_str!("shaders/ibl.wgsl");
pub const IBL_CONVERT: &str = include_str!("shaders/ibl_convert.wgsl");
pub const IBL_DOWNSAMPLE: &str = include_str!("shaders/ibl_downsample.wgsl");
pub const IBL_PREFILTER: &str = include_str!("shaders/ibl_prefilter.wgsl");
pub const IBL_SH: &str = include_str!("shaders/ibl_sh.wgsl");
pub const IBL_DFG: &str = include_str!("shaders/ibl_dfg.wgsl");

pub const NO_PROGRAM: &str =
    "fn program_surface(in: MeshOut, surface: Surface) -> Surface { return surface; }";

pub fn with_program<'a>(parts: &[&'a str], program: &'a str) -> Vec<&'a str> {
    parts.iter().copied().chain([program]).collect()
}

pub const FORWARD_PARTS: [&str; 11] = [
    GLOBALS, FULLSCREEN, MATH, COLOR, COMMON, MATERIAL, BRDF, SHADING, FORWARD, LAMPS, UNTRACED,
];
#[cfg(not(target_arch = "wasm32"))]
pub const fn traced_parts(bounce: &'static str) -> [&'static str; 13] {
    [
        RAYS, GLOBALS, FULLSCREEN, MATH, COLOR, COMMON, MATERIAL, BRDF, SHADING, FORWARD, LAMPS,
        TRACED, bounce,
    ]
}
pub const PREPASS_PARTS: [&str; 6] = [GLOBALS, MATH, COLOR, COMMON, MATERIAL, PREPASS];
pub const SHADOW_PARTS: [&str; 5] = [GLOBALS, COLOR, COMMON, MATERIAL, SHADOW];
pub const REFLECT_PARTS: [&str; 5] = [GLOBALS, FULLSCREEN, MATH, SHADING, REFLECT];
pub const MORPH_PARTS: [&str; 1] = [MORPH];
pub const SKIN_PARTS: [&str; 1] = [SKIN];
pub const BEND_PARTS: [&str; 2] = [GLOBALS, BEND];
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
    use zenith_core::shader::{check_traced, check_wgsl};

    #[test]
    fn every_pbr_composition_is_valid_wgsl() {
        check_wgsl("pbr.forward", &with_program(&FORWARD_PARTS, NO_PROGRAM)).unwrap();
        for bounce in [BOUNCE, UNBOUNCED] {
            let hits = crate::hits::hit_programs(&[]);
            let mut parts = with_program(&traced_parts(bounce), NO_PROGRAM);
            parts.push(&hits);
            let parts = parts.join("\n");
            check_traced("pbr.traced", &[&parts]).unwrap();
        }
        check_wgsl("pbr.prepass", &with_program(&PREPASS_PARTS, NO_PROGRAM)).unwrap();
        check_wgsl("pbr.shadow", &with_program(&SHADOW_PARTS, NO_PROGRAM)).unwrap();
        check_wgsl("pbr.morph", &MORPH_PARTS).unwrap();
        check_wgsl("pbr.skin", &SKIN_PARTS).unwrap();
        let still = "fn program_bend(p: vec3f, n: vec3f, time: f32) -> f32 { return 0.0; }";
        check_wgsl("pbr.bend", &with_program(&BEND_PARTS, still)).unwrap();
        check_wgsl("pbr.cluster", &CLUSTER_PARTS).unwrap();
        check_wgsl("pbr.reflect", &REFLECT_PARTS).unwrap();
        for (label, kernel) in IBL_KERNELS {
            check_wgsl(label, &ibl_parts(kernel)).unwrap();
        }
    }
}
