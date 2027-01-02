mod accumulate;
mod ao;
mod bloom;
mod common;
mod depth;
mod dof;
mod exposure;
mod finish;
mod grain;
mod jitter;
mod motion;
mod motion_blur;
mod stack;
mod stage;
mod taa;
mod tonemap;
mod upscale;

pub use accumulate::{Accumulate, AccumulateSettings};
pub use ao::{
    AO_FORMAT, AO_READ, AoComposite, AoInputs, AoOutput, AoSettings, Gtao, HALF_AO_FORMAT, HalfAo,
};
pub use bloom::{Bloom, BloomOutput};
pub use common::{Getter, HISTORY_FORMAT, LDR_FORMAT, Resolution};
pub use depth::DepthResolve;
pub use dof::{DepthOfField, DofInputs, DofOutput, DofSettings};
pub use exposure::{
    AutoExposure, ExposureBuffer, ExposureOutput, ExposureResolve, ExposureSettings, adapt_ev,
    exposure_for_ev,
};
pub use finish::{
    Finish, FinishAlpha, FinishInputs, FinishSettings, FinishTarget, GradeSettings, GrainSettings,
    LensSettings, white_balance,
};
pub use jitter::{halton, jitter, phase_count};
pub use motion_blur::{MotionBlur, MotionBlurInputs, MotionBlurOutput, MotionBlurSettings};
pub use stack::{PostError, PostPasses, PostStack};
pub use stage::StagePass;
pub use taa::{
    SURFACE_VELOCITY_FORMAT, Taa, TaaInputs, TaaOutput, TaaSettings, VELOCITY_FORMAT, Velocity,
};
pub use tonemap::{Tonemap, TonemapSettings, Tonemapper};
pub use upscale::{Easu, Rcas, SharpenSettings};

use zenith_core::Gpu;
use zenith_core::graph::{Graph, PassHandle, TargetId};

pub const DEFAULT_BLOOM_LEVELS: u32 = 6;

#[derive(Clone, Copy, Debug)]
pub struct PostChain {
    pub bloom: BloomOutput,
    pub tonemap: PassHandle<Tonemap>,
}

impl PostChain {
    pub fn add<W: 'static>(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        hdr: TargetId,
        settings: TonemapSettings,
    ) -> Self {
        let bloom = Bloom::add(graph, gpu, hdr, DEFAULT_BLOOM_LEVELS);
        let tonemap = Tonemap::add(graph, gpu, hdr, Some(bloom.chain), settings);
        Self { bloom, tonemap }
    }
}

#[cfg(test)]
mod tests {
    use zenith_core::shader::{self, check_wgsl};

    #[test]
    fn post_shaders_are_valid_wgsl() {
        check_wgsl(
            "bloom",
            &[
                shader::GLOBALS,
                shader::FULLSCREEN,
                shader::COLOR,
                include_str!("bloom.wgsl"),
            ],
        )
        .unwrap();
        check_wgsl(
            "tonemap",
            &[
                shader::GLOBALS,
                shader::FULLSCREEN,
                shader::COLOR,
                shader::MATH,
                crate::tonemap::CURVES,
                include_str!("tonemap.wgsl"),
            ],
        )
        .unwrap();
    }

    #[test]
    fn accumulate_shader_is_valid_wgsl() {
        check_wgsl("accumulate", &crate::accumulate::PARTS).unwrap();
    }

    #[test]
    fn taa_shaders_are_valid_wgsl() {
        use crate::taa::{Motion, shader_parts};
        check_wgsl("taa", &shader_parts(Motion::Camera, false)).unwrap();
        check_wgsl("taa.velocity", &shader_parts(Motion::Objects, false)).unwrap();
        check_wgsl("taa.surfaces", &shader_parts(Motion::Surfaces, false)).unwrap();
        check_wgsl("taa.alpha", &shader_parts(Motion::Camera, true)).unwrap();
    }

    #[test]
    fn finish_shaders_are_valid_wgsl() {
        use crate::finish::{ALPHA_IN_COLOR, ALPHA_IN_TARGET, OPAQUE_OUTPUT, shader_parts};
        check_wgsl("finish", &shader_parts(false, OPAQUE_OUTPUT)).unwrap();
        check_wgsl("finish.exposure", &shader_parts(true, OPAQUE_OUTPUT)).unwrap();
        check_wgsl("finish.alpha", &shader_parts(true, ALPHA_IN_COLOR)).unwrap();
        check_wgsl("finish.alpha_target", &shader_parts(false, ALPHA_IN_TARGET)).unwrap();
    }

    #[test]
    fn dof_shaders_are_valid_wgsl() {
        for stage in crate::dof::STAGES {
            check_wgsl("dof", &crate::dof::shader_parts(stage)).unwrap();
        }
    }

    #[test]
    fn ao_shaders_are_valid_wgsl() {
        check_wgsl("ao", &crate::ao::main_parts(false)).unwrap();
        check_wgsl("ao.normals", &crate::ao::main_parts(true)).unwrap();
        check_wgsl("ao.far", &crate::ao::far_parts()).unwrap();
        check_wgsl("ao.filter", &crate::ao::filter_parts()).unwrap();
        for stage in crate::ao::READERS {
            check_wgsl("ao.reader", &crate::ao::reading_parts(stage)).unwrap();
        }
    }

    #[test]
    fn upscale_shaders_are_valid_wgsl() {
        check_wgsl("easu", &crate::upscale::easu_parts()).unwrap();
        check_wgsl("rcas", &crate::upscale::rcas_parts()).unwrap();
    }

    #[test]
    fn motion_blur_shaders_are_valid_wgsl() {
        check_wgsl("motion_blur", &crate::motion_blur::shader_parts(false)).unwrap();
        check_wgsl(
            "motion_blur.velocity",
            &crate::motion_blur::shader_parts(true),
        )
        .unwrap();
    }

    #[test]
    fn depth_resolve_shader_is_valid_wgsl() {
        check_wgsl("depth.resolve", &crate::depth::shader_parts()).unwrap();
    }

    #[test]
    fn exposure_shader_is_valid_wgsl() {
        check_wgsl("exposure", &crate::exposure::shader_parts()).unwrap();
    }
}
