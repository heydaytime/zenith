use zenith_core::Gpu;
use zenith_core::graph::{
    Graph, Pass, PassCx, PassError, PassHandle, PassIo, ResizeCx, TargetDesc, TargetId,
};
use zenith_core::shader;
use zenith_core::texture::memory::TrackedBuffer;
use zenith_core::wgpu;

use crate::common::{self, Getter, Resolution};
use crate::stage::{Binding, Stage, StageDesc, StagePass};

const COMMON: &str = include_str!("dof_common.wgsl");
const RADII: &str = include_str!("dof_radii.wgsl");
const PREPARE: &str = include_str!("dof_prepare.wgsl");
const TILES: &str = include_str!("dof_tiles.wgsl");
const HEX_FIRST: &str = include_str!("dof_hex_first.wgsl");
const HEX_SECOND: &str = include_str!("dof_hex_second.wgsl");
const COMPOSITE: &str = include_str!("dof_composite.wgsl");

const LAYER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const COC_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const TILE: f32 = 16.0;
const MAX_RADIUS_PX: f32 = 32.0;

pub(crate) fn shader_parts(stage: &'static str) -> [&'static str; 5] {
    let radii = if stage == HEX_FIRST || stage == HEX_SECOND {
        RADII
    } else {
        ""
    };
    [shader::GLOBALS, shader::FULLSCREEN, COMMON, radii, stage]
}

#[cfg(test)]
pub(crate) const STAGES: [&str; 5] = [PREPARE, TILES, HEX_FIRST, HEX_SECOND, COMPOSITE];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DofSettings {
    pub focus_distance: f32,
    pub f_stop: f32,
    pub focal_length_mm: f32,
    pub aperture_rotation: f32,
    pub max_radius: f32,
}

impl Default for DofSettings {
    fn default() -> Self {
        Self {
            focus_distance: 8.0,
            f_stop: 2.8,
            focal_length_mm: 50.0,
            aperture_rotation: 0.0,
            max_radius: 0.025,
        }
    }
}

impl DofSettings {
    fn focus(&self) -> f32 {
        self.focus_distance
            .max(self.focal_length_mm / 1000.0 * 1.01)
    }

    pub fn lens_factor(&self) -> f32 {
        let focal = (self.focal_length_mm / 1000.0).max(1e-4);
        focal / (self.f_stop.max(0.5) * (self.focus() - focal))
    }

    pub fn coc_radius_px(&self, distance: f32, image_height: f32, fov_y: f32) -> f32 {
        let diameter = self.lens_factor() * image_height / (2.0 * (fov_y * 0.5).tan())
            * (1.0 - self.focus() / distance);
        let limit = self.max_radius_px(image_height);
        (diameter * 0.5).clamp(-limit, limit)
    }

    pub fn max_radius_px(&self, image_height: f32) -> f32 {
        (self.max_radius * image_height).clamp(0.0, MAX_RADIUS_PX)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DofInputs {
    pub color: TargetId,
    pub depth: TargetId,
    pub resolution: Resolution,
}

#[derive(Debug)]
pub struct DofOutput<W> {
    pub prepare: PassHandle<DepthOfField<W>>,
    pub color: TargetId,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    lens: f32,
    focus: f32,
    image_height: f32,
    max_radius: f32,
    rotation: f32,
    pad: [f32; 3],
    full_size: [f32; 2],
    depth_size: [f32; 2],
}

#[derive(Debug)]
pub struct DepthOfField<W> {
    settings: Getter<W, DofSettings>,
    inputs: DofInputs,
    params: TrackedBuffer,
    stage: Stage,
    sizes: ([f32; 2], [f32; 2]),
}

impl<W: 'static> DepthOfField<W> {
    pub fn add(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        inputs: DofInputs,
        settings: Getter<W, DofSettings>,
    ) -> DofOutput<W> {
        let res = inputs.resolution;
        let mut half = |label| graph.transient(TargetDesc::new(label, LAYER_FORMAT, res.size(0.5)));
        let far = half("dof.far");
        let near = half("dof.near");
        let far_vertical = half("dof.far_vertical");
        let far_both = half("dof.far_both");
        let near_vertical = half("dof.near_vertical");
        let near_both = half("dof.near_both");
        let far_blur = half("dof.far_blur");
        let near_blur = half("dof.near_blur");
        let coc = graph.transient(TargetDesc::new("dof.coc", COC_FORMAT, res.size(0.5)));
        let coarse = graph.transient(TargetDesc::new(
            "dof.tiles_coarse",
            COC_FORMAT,
            res.size(0.5 / 4.0),
        ));
        let tiles = graph.transient(TargetDesc::new(
            "dof.tiles",
            COC_FORMAT,
            res.size(0.5 / TILE),
        ));
        let output = graph.transient(TargetDesc::new(
            "dof.color",
            gpu.hdr_format(),
            res.size(1.0),
        ));
        let params = common::uniform::<Params>(gpu, "dof.params");
        let buffer: wgpu::Buffer = (*params).clone();
        let stage = |label, source, entry, reads, writes, formats: &[wgpu::TextureFormat]| {
            Stage::new(
                gpu,
                StageDesc {
                    label,
                    shader: &shader_parts(source),
                    entry,
                    reads,
                    writes,
                    formats,
                },
                buffer.clone(),
            )
        };
        let layers = [LAYER_FORMAT; 4];
        let prepare = stage(
            "dof.prepare",
            PREPARE,
            "prepare",
            vec![
                Binding::Color(0, inputs.color),
                Binding::Depth(1, inputs.depth),
            ],
            vec![far, near, coc],
            &[LAYER_FORMAT, LAYER_FORMAT, COC_FORMAT],
        );
        let stages = [
            stage(
                "dof.tiles_coarse",
                TILES,
                "tiles_coarse",
                vec![Binding::Color(0, coc)],
                vec![coarse],
                &[COC_FORMAT],
            ),
            stage(
                "dof.tiles",
                TILES,
                "tiles",
                vec![Binding::Color(0, coarse)],
                vec![tiles],
                &[COC_FORMAT],
            ),
            stage(
                "dof.hex_first",
                HEX_FIRST,
                "hex_first",
                vec![
                    Binding::Color(0, far),
                    Binding::Color(1, near),
                    Binding::Color(4, coc),
                    Binding::Color(5, tiles),
                ],
                vec![far_vertical, far_both, near_vertical, near_both],
                &layers,
            ),
            stage(
                "dof.hex_second",
                HEX_SECOND,
                "hex_second",
                vec![
                    Binding::Color(0, far_vertical),
                    Binding::Color(1, far_both),
                    Binding::Color(2, near_vertical),
                    Binding::Color(3, near_both),
                    Binding::Color(4, coc),
                    Binding::Color(5, tiles),
                ],
                vec![far_blur, near_blur],
                &layers[..2],
            ),
            stage(
                "dof.composite",
                COMPOSITE,
                "composite",
                vec![
                    Binding::Color(0, inputs.color),
                    Binding::Depth(1, inputs.depth),
                    Binding::Color(2, far_blur),
                    Binding::Color(3, near_blur),
                ],
                vec![output],
                &[gpu.hdr_format()],
            ),
        ];
        let prepare = graph.add_pass(Self {
            settings,
            inputs,
            params,
            stage: prepare,
            sizes: ([1.0; 2], [1.0; 2]),
        });
        for stage in stages {
            graph.add_pass(StagePass::new(stage));
        }
        DofOutput {
            prepare,
            color: output,
        }
    }

    fn params(&self, settings: &DofSettings) -> Params {
        let image_height = self.sizes.0[1];
        Params {
            lens: settings.lens_factor(),
            focus: settings.focus(),
            image_height,
            max_radius: settings.max_radius_px(image_height),
            rotation: settings.aperture_rotation,
            pad: [0.0; 3],
            full_size: self.sizes.0,
            depth_size: self.sizes.1,
        }
    }
}

impl<W: 'static> Pass<W> for DepthOfField<W> {
    fn name(&self) -> &'static str {
        self.stage.label
    }

    fn declare(&self, io: &mut PassIo) {
        self.stage.declare(io);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        self.sizes = (
            common::extent_of(cx.targets, self.inputs.color),
            common::extent_of(cx.targets, self.inputs.depth),
        );
        self.stage.resize(cx)
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let settings = (self.settings)(world);
        common::write(cx.gpu, &self.params, &self.params(&settings));
        self.stage.draw(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thin_lens_radius_px(settings: &DofSettings, distance: f32, height: f32, fov: f32) -> f32 {
        let focal = settings.focal_length_mm / 1000.0;
        let aperture = focal / settings.f_stop;
        let sensor = 2.0 * focal * (fov * 0.5).tan();
        let focus = settings.focus_distance;
        let diameter = aperture * focal * (distance - focus) / (distance * (focus - focal));
        diameter / sensor * height * 0.5
    }

    #[test]
    fn circle_of_confusion_matches_the_thin_lens_equation() {
        let settings = DofSettings {
            focus_distance: 3.0,
            f_stop: 1.8,
            focal_length_mm: 50.0,
            max_radius: 1.0,
            ..DofSettings::default()
        };
        let fov = 40.0_f32.to_radians();
        for distance in [0.5, 1.0, 2.0, 3.0, 5.0, 20.0, 400.0] {
            let expected = thin_lens_radius_px(&settings, distance, 1080.0, fov).clamp(-32.0, 32.0);
            let got = settings.coc_radius_px(distance, 1080.0, fov);
            assert!(
                (got - expected).abs() < 1e-3,
                "{distance}: {got} vs {expected}"
            );
        }
    }

    #[test]
    fn focus_plane_is_sharp_and_near_is_negative() {
        let settings = DofSettings::default();
        let fov = 45.0_f32.to_radians();
        assert!(
            settings
                .coc_radius_px(settings.focus_distance, 1080.0, fov)
                .abs()
                < 1e-4
        );
        assert!(settings.coc_radius_px(1.0, 1080.0, fov) < 0.0);
        assert!(settings.coc_radius_px(30.0, 1080.0, fov) > 0.0);
    }

    #[test]
    fn wider_aperture_blurs_more_and_radius_is_clamped() {
        let fov = 45.0_f32.to_radians();
        let narrow = DofSettings {
            f_stop: 8.0,
            ..DofSettings::default()
        };
        let wide = DofSettings {
            f_stop: 1.4,
            ..DofSettings::default()
        };
        let far = 1.0e6;
        assert!(wide.coc_radius_px(far, 1080.0, fov) > narrow.coc_radius_px(far, 1080.0, fov));
        let limit = wide.max_radius_px(1080.0);
        assert!(wide.coc_radius_px(0.06, 1080.0, fov) >= -limit - 1e-4);
        assert!((limit - 27.0).abs() < 1e-4);
        assert!((wide.max_radius_px(2160.0) - MAX_RADIUS_PX).abs() < 1e-4);
    }
}
