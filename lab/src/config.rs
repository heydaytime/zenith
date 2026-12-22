use zenith_core::ZenithError;
use zenith_core::glam::Vec3;
use zenith_post::{
    AoSettings, DofSettings, ExposureSettings, FinishSettings, MotionBlurSettings, SharpenSettings,
    TaaSettings, TonemapSettings, Tonemapper,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Msaa,
    Props,
    Taa,
    Dof,
    Exposure,
    Ao,
    AoComposite,
    Upscale,
    MotionBlur,
}

impl Effect {
    const fn bit(self) -> u32 {
        1 << self as u32
    }

    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "msaa" => Self::Msaa,
            "props" => Self::Props,
            "taa" => Self::Taa,
            "dof" => Self::Dof,
            "exposure" => Self::Exposure,
            "ao" => Self::Ao,
            "ao_composite" => Self::AoComposite,
            "upscale" => Self::Upscale,
            "motion_blur" => Self::MotionBlur,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effects(u32);

impl Default for Effects {
    fn default() -> Self {
        Self(Effect::Msaa.bit())
    }
}

impl Effects {
    pub fn has(self, effect: Effect) -> bool {
        self.0 & effect.bit() != 0
    }

    pub fn set(&mut self, effect: Effect, on: bool) {
        if on {
            self.0 |= effect.bit();
        } else {
            self.0 &= !effect.bit();
        }
    }

    pub fn bits(self) -> u32 {
        self.0
    }

    pub fn is_default(self) -> bool {
        self == Self::default()
    }

    pub fn samples(self) -> u32 {
        if self.has(Effect::Msaa) && !self.has(Effect::Taa) {
            4
        } else {
            1
        }
    }
}

pub const LAB_TONEMAP: TonemapSettings = TonemapSettings {
    exposure: 1.0,
    tonemapper: Tonemapper::AgX,
    bloom_strength: 0.12,
    vignette: 0.4,
    dither: true,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabPost {
    pub taa: TaaSettings,
    pub dof: DofSettings,
    pub exposure: ExposureSettings,
    pub ao: AoSettings,
    pub sharpen: SharpenSettings,
    pub motion_blur: MotionBlurSettings,
    pub finish: FinishSettings,
}

impl Default for LabPost {
    fn default() -> Self {
        Self {
            taa: TaaSettings::default(),
            dof: DofSettings {
                focus_distance: 8.0,
                f_stop: 1.0,
                focal_length_mm: 100.0,
                ..DofSettings::default()
            },
            exposure: ExposureSettings::default(),
            ao: AoSettings::default(),
            sharpen: SharpenSettings::default(),
            motion_blur: MotionBlurSettings::default(),
            finish: FinishSettings::from(LAB_TONEMAP),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraCommand {
    pub orbit: Option<f32>,
    pub pose: Option<(f32, f32, f32)>,
    pub sweep: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Applied {
    Effects,
    Settings,
    Camera(CameraCommand),
    Scale(Option<f32>),
}

fn bad(command: &str, expected: &'static str) -> ZenithError {
    ZenithError::BadCommand {
        command: command.to_owned(),
        expected,
    }
}

fn one(command: &str, arguments: &[f32]) -> Result<f32, ZenithError> {
    match arguments {
        [value] if value.is_finite() => Ok(*value),
        _ => Err(bad(command, "one finite number")),
    }
}

fn switch(command: &str, arguments: &[f32]) -> Result<bool, ZenithError> {
    match arguments {
        [] => Ok(true),
        [value] if value.is_finite() => Ok(*value > 0.5),
        _ => Err(bad(command, "nothing, 0 or 1")),
    }
}

fn three(command: &str, arguments: &[f32]) -> Result<Vec3, ZenithError> {
    match arguments {
        [value] if value.is_finite() => Ok(Vec3::splat(*value)),
        [r, g, b] if [r, g, b].iter().all(|value| value.is_finite()) => Ok(Vec3::new(*r, *g, *b)),
        _ => Err(bad(command, "one or three finite numbers")),
    }
}

fn pair(command: &str, arguments: &[f32]) -> Result<(f32, Option<f32>), ZenithError> {
    match arguments {
        [a] if a.is_finite() => Ok((*a, None)),
        [a, b] if a.is_finite() && b.is_finite() => Ok((*a, Some(*b))),
        _ => Err(bad(command, "one or two finite numbers")),
    }
}

pub fn apply(
    effects: &mut Effects,
    post: &mut LabPost,
    command: &str,
    arguments: &[f32],
) -> Result<Option<Applied>, ZenithError> {
    if let Some(effect) = Effect::named(command) {
        effects.set(effect, switch(command, arguments)?);
        return Ok(Some(Applied::Effects));
    }
    let grade = &mut post.finish.grade;
    match command {
        "taa_history" => post.taa.history_frames = one(command, arguments)?.max(1.0),
        "taa_gamma" => post.taa.variance_gamma = one(command, arguments)?.max(0.1),
        "dof_focus" => post.dof.focus_distance = one(command, arguments)?.max(0.05),
        "dof_fstop" => post.dof.f_stop = one(command, arguments)?.max(0.5),
        "dof_focal" => post.dof.focal_length_mm = one(command, arguments)?.max(1.0),
        "dof_rotation" => post.dof.aperture_rotation = one(command, arguments)?,
        "dof_max" => post.dof.max_radius = one(command, arguments)?.clamp(0.0, 0.05),
        "exposure_comp" => post.exposure.compensation = one(command, arguments)?,
        "exposure_speed" => {
            let (brighten, darken) = pair(command, arguments)?;
            post.exposure.speed_brighten = brighten.max(0.0);
            post.exposure.speed_darken = darken.unwrap_or(brighten).max(0.0);
        }
        "exposure_range" => {
            let (low, high) = pair(command, arguments)?;
            post.exposure.min_ev = low;
            post.exposure.max_ev = high.unwrap_or(post.exposure.max_ev).max(low);
        }
        "ao_radius" => post.ao.radius = one(command, arguments)?.max(0.01),
        "ao_power" => post.ao.power = one(command, arguments)?.max(0.0),
        "ao_quality" => {
            let (slices, steps) = pair(command, arguments)?;
            post.ao.slices = slices.clamp(1.0, 8.0) as u32;
            post.ao.steps = steps.map_or(post.ao.steps, |steps| steps.clamp(1.0, 16.0) as u32);
        }
        "shutter" => post.motion_blur.shutter = one(command, arguments)?.clamp(0.0, 1.0),
        "sharpen" => post.sharpen.sharpness = one(command, arguments)?.clamp(0.0, 1.0),
        "ev" => post.finish.exposure = one(command, arguments)?.exp2(),
        "wb" => {
            let (temperature, tint) = pair(command, arguments)?;
            grade.temperature = temperature.clamp(-100.0, 100.0);
            grade.tint = tint.unwrap_or(grade.tint).clamp(-100.0, 100.0);
        }
        "lift" => grade.lift = three(command, arguments)?,
        "gamma" => grade.gamma = three(command, arguments)?.max(Vec3::splat(0.05)),
        "gain" => grade.gain = three(command, arguments)?.max(Vec3::ZERO),
        "contrast" => grade.contrast = one(command, arguments)?.max(0.05),
        "saturation" => grade.saturation = one(command, arguments)?.max(0.0),
        "ca" => post.finish.lens.chromatic_aberration = one(command, arguments)?.max(0.0),
        "vignette" => post.finish.lens.vignette = one(command, arguments)?.max(0.0),
        "grain" => {
            let (intensity, size) = pair(command, arguments)?;
            post.finish.grain.intensity = intensity.max(0.0);
            post.finish.grain.size = size.unwrap_or(post.finish.grain.size).max(1.0);
        }
        "bloom" => post.finish.bloom_strength = one(command, arguments)?.max(0.0),
        "orbit" => {
            return Ok(Some(Applied::Camera(CameraCommand {
                orbit: Some(one(command, arguments)?),
                ..CameraCommand::default()
            })));
        }
        "pose" => {
            let [yaw, pitch, distance] = arguments else {
                return Err(bad(command, "yaw, pitch and distance"));
            };
            return Ok(Some(Applied::Camera(CameraCommand {
                pose: Some((*yaw, *pitch, distance.max(0.5))),
                ..CameraCommand::default()
            })));
        }
        "sweep" => {
            return Ok(Some(Applied::Camera(CameraCommand {
                sweep: Some(one(command, arguments)?.max(0.0)),
                ..CameraCommand::default()
            })));
        }
        "scale" => {
            let scale = one(command, arguments)?;
            return Ok(Some(Applied::Scale(
                (scale > 0.0).then(|| scale.clamp(0.25, 1.0)),
            )));
        }
        _ => return Ok(None),
    }
    Ok(Some(Applied::Settings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_switches_toggle_bits_and_taa_disables_msaa() {
        let mut effects = Effects::default();
        let mut post = LabPost::default();
        assert!(effects.is_default());
        assert_eq!(effects.samples(), 4);
        apply(&mut effects, &mut post, "taa", &[1.0]).unwrap();
        assert!(effects.has(Effect::Taa));
        assert_eq!(effects.samples(), 1);
        apply(&mut effects, &mut post, "taa", &[0.0]).unwrap();
        assert!(effects.is_default());
    }

    #[test]
    fn settings_commands_update_the_world_and_reject_bad_arguments() {
        let mut effects = Effects::default();
        let mut post = LabPost::default();
        apply(&mut effects, &mut post, "dof_focus", &[3.5]).unwrap();
        assert!((post.dof.focus_distance - 3.5).abs() < f32::EPSILON);
        apply(&mut effects, &mut post, "lift", &[0.01, 0.0, -0.01]).unwrap();
        assert!((post.finish.grade.lift.x - 0.01).abs() < f32::EPSILON);
        assert!(apply(&mut effects, &mut post, "dof_focus", &[]).is_err());
        assert!(apply(&mut effects, &mut post, "taa", &[1.0, 2.0]).is_err());
        assert_eq!(
            apply(&mut effects, &mut post, "unknown", &[]).unwrap(),
            None
        );
    }
}
