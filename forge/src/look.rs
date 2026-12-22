use zenith_core::ZenithError;
use zenith_core::camera::OrbitPose;
use zenith_core::glam::Vec3;
use zenith_pbr::PbrScene;
use zenith_post::{
    AoSettings, DofSettings, FinishSettings, GradeSettings, GrainSettings, LensSettings,
    TaaSettings, Tonemapper,
};

use crate::lights::LIGHTS_MAX;
use crate::set::{DESIGNED, INSTANCES_MAX};
use crate::shots::FRONT;

const SHOT_COUNT: u32 = 6;

const fn view(yaw_offset: f32, distance: f32, pitch: f32, height: f32) -> OrbitPose {
    OrbitPose {
        target: Vec3::new(0.0, height, 0.0),
        distance,
        yaw: std::f32::consts::FRAC_PI_2 - FRONT + yaw_offset,
        pitch,
    }
}

pub const VIEWS: [OrbitPose; 5] = [
    view(-0.16, 6.2, -0.02, 2.45),
    view(-0.1, 2.6, 0.03, 2.12),
    view(1.047, 12.5, 0.04, 1.4),
    view(0.45, 40.0, 0.55, 3.0),
    view(2.2, 7.5, 0.08, 2.0),
];

pub fn sun_direction(azimuth_degrees: f32, elevation_degrees: f32) -> Vec3 {
    let (sin_azimuth, cos_azimuth) = azimuth_degrees.to_radians().sin_cos();
    let (sin_elevation, cos_elevation) = elevation_degrees.to_radians().sin_cos();
    Vec3::new(
        cos_elevation * sin_azimuth,
        sin_elevation,
        cos_elevation * cos_azimuth,
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PostLook {
    pub finish: FinishSettings,
    pub taa: TaaSettings,
    pub dof: DofSettings,
    pub ao: AoSettings,
}

impl Default for PostLook {
    fn default() -> Self {
        Self {
            finish: FinishSettings {
                exposure: 1.0,
                tonemapper: Tonemapper::AgX,
                bloom_strength: 0.06,
                dither: true,
                grade: GradeSettings {
                    temperature: 0.0,
                    tint: 0.0,
                    lift: Vec3::new(0.004, 0.006, 0.014),
                    gamma: Vec3::new(1.0, 0.99, 0.97),
                    gain: Vec3::new(1.04, 1.0, 0.96),
                    contrast: 1.12,
                    saturation: 1.08,
                },
                lens: LensSettings {
                    chromatic_aberration: 0.35,
                    vignette: 0.5,
                },
                grain: GrainSettings {
                    intensity: 0.035,
                    size: 1.6,
                },
            },
            taa: TaaSettings::default(),
            dof: DofSettings {
                f_stop: 2.8,
                focal_length_mm: 50.0,
                max_radius: 0.022,
                ..DofSettings::default()
            },
            ao: AoSettings {
                radius: 0.7,
                falloff: 0.6,
                power: 1.6,
                slices: 2,
                steps: 4,
                max_radius: 0.1,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each switch is an independent command toggle"
)]
pub struct Look {
    pub instances: u32,
    pub lights: u32,
    pub view: u32,
    pub spin: f32,
    pub taa: bool,
    pub dof: bool,
    pub ao: bool,
    pub reflect: bool,
    pub focus: Option<f32>,
    pub f_stop: f32,
    pub fov: f32,
    pub exposure: f32,
    pub tonemapper: Tonemapper,
    pub bloom: f32,
    pub environment: f32,
    pub sky: f32,
    pub sun: (f32, f32),
    pub sunlight: f32,
    pub shadows: bool,
    pub fog: f32,
    pub speed: f32,
    pub glow: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            instances: DESIGNED,
            lights: 512,
            view: 0,
            spin: 0.02,
            taa: true,
            dof: true,
            ao: false,
            reflect: true,
            focus: None,
            f_stop: 4.0,
            fov: 34.0,
            exposure: 1.0,
            tonemapper: Tonemapper::AgX,
            bloom: 0.06,
            environment: 0.02,
            sky: 0.012,
            sun: (142.7, 6.0),
            sunlight: 2.2,
            shadows: true,
            fog: 0.03,
            speed: 1.0,
            glow: 90.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Change {
    pub rebuild: bool,
    pub instances: bool,
    pub view: Option<(OrbitPose, f32)>,
    pub shot: Option<(usize, bool)>,
}

fn bad(command: &str, expected: &'static str) -> ZenithError {
    ZenithError::BadCommand {
        command: command.to_owned(),
        expected,
    }
}

fn one(command: &str, arguments: &[f32], expected: &'static str) -> Result<f32, ZenithError> {
    match arguments {
        [value] if value.is_finite() => Ok(*value),
        _ => Err(bad(command, expected)),
    }
}

fn index(value: f32, max: u32) -> Option<u32> {
    (value >= 0.0 && value <= max as f32 && value.fract() == 0.0).then_some(value as u32)
}

fn count(
    command: &str,
    arguments: &[f32],
    max: u32,
    expected: &'static str,
) -> Result<u32, ZenithError> {
    index(one(command, arguments, expected)?, max).ok_or_else(|| bad(command, expected))
}

fn switch(command: &str, arguments: &[f32]) -> Result<bool, ZenithError> {
    Ok(count(command, arguments, 1, "0 or 1")? == 1)
}

impl Look {
    pub fn command(&mut self, command: &str, arguments: &[f32]) -> Result<Change, ZenithError> {
        let mut change = Change::default();
        match command {
            "instances" => {
                self.instances = count(
                    command,
                    arguments,
                    INSTANCES_MAX,
                    "an instance count from 0 to 32768",
                )?;
                change.instances = true;
            }
            "lights" => {
                self.lights = count(
                    command,
                    arguments,
                    LIGHTS_MAX,
                    "a light count from 0 to 1024",
                )?;
            }
            "view" => {
                let expected = "a view index from 0 to 4, then optionally a flight time in seconds";
                let (index, seconds) = match arguments {
                    [index] => (*index, 0.0),
                    [index, seconds] if *seconds >= 0.0 => (*index, *seconds),
                    _ => return Err(bad(command, expected)),
                };
                if index < 0.0 || index.fract() != 0.0 || index as usize >= VIEWS.len() {
                    return Err(bad(command, expected));
                }
                self.view = index as u32;
                change.view = Some((VIEWS[self.view as usize], seconds.max(1.0e-3)));
            }
            "pose" => {
                let expected = "yaw and pitch in radians, a distance in metres, then optionally the target height";
                let (yaw, pitch, distance, height) = match arguments {
                    [yaw, pitch, distance] => (*yaw, *pitch, *distance, 2.1),
                    [yaw, pitch, distance, height] => (*yaw, *pitch, *distance, *height),
                    _ => return Err(bad(command, expected)),
                };
                if ![yaw, pitch, distance, height]
                    .iter()
                    .all(|value| value.is_finite())
                    || distance <= 0.0
                    || pitch.abs() >= 1.5
                {
                    return Err(bad(command, expected));
                }
                change.view = Some((
                    OrbitPose {
                        target: Vec3::new(0.0, height, 0.0),
                        distance,
                        yaw,
                        pitch,
                    },
                    1.0e-3,
                ));
            }
            "shot" => {
                let expected = "a shot index from 0 to 5, then optionally 1 to play the rest of the reel after it";
                let (shot, chain) = match arguments {
                    [shot] => (*shot, 0.0),
                    [shot, chain] => (*shot, *chain),
                    _ => return Err(bad(command, expected)),
                };
                let shot = index(shot, SHOT_COUNT - 1).ok_or_else(|| bad(command, expected))?;
                let chain = index(chain, 1).ok_or_else(|| bad(command, expected))?;
                if !self.dof {
                    self.dof = true;
                    change.rebuild = true;
                }
                change.shot = Some((shot as usize, chain == 1));
            }
            "sun" => match arguments {
                [azimuth, elevation]
                    if azimuth.is_finite() && (-90.0..=90.0).contains(elevation) =>
                {
                    self.sun = (*azimuth, *elevation);
                }
                _ => {
                    return Err(bad(
                        command,
                        "azimuth and elevation in degrees, elevation within ±90",
                    ));
                }
            },
            "sunlight" => {
                self.sunlight = one(command, arguments, "a sun illuminance")?.max(0.0);
            }
            "spin" => {
                self.spin = one(
                    command,
                    arguments,
                    "an auto-rotate speed in radians per second",
                )?;
            }
            "taa" => {
                self.taa = switch(command, arguments)?;
                change.rebuild = true;
            }
            "dof" => {
                self.dof = switch(command, arguments)?;
                change.rebuild = true;
            }
            "ao" => {
                self.ao = switch(command, arguments)?;
                change.rebuild = true;
            }
            "reflect" => {
                self.reflect = switch(command, arguments)?;
                change.rebuild = true;
            }
            "focus" => {
                let distance = one(
                    command,
                    arguments,
                    "a focus distance in metres, or 0 to follow the orbit target",
                )?;
                self.focus = (distance > 0.0).then_some(distance);
            }
            "fstop" => {
                let f_stop = one(command, arguments, "an f-number above 0")?;
                if f_stop <= 0.0 {
                    return Err(bad(command, "an f-number above 0"));
                }
                self.f_stop = f_stop;
            }
            "fov" => {
                let fov = one(command, arguments, "a vertical field of view in degrees")?;
                if !(5.0..=120.0).contains(&fov) {
                    return Err(bad(
                        command,
                        "a vertical field of view from 5 to 120 degrees",
                    ));
                }
                self.fov = fov;
            }
            "exposure" => {
                self.exposure = one(command, arguments, "an exposure multiplier")?.max(0.0);
            }
            "tonemap" => {
                self.tonemapper = match count(
                    command,
                    arguments,
                    2,
                    "0 (AgX), 1 (PBR Neutral) or 2 (clamp)",
                )? {
                    0 => Tonemapper::AgX,
                    1 => Tonemapper::PbrNeutral,
                    _ => Tonemapper::Clamp,
                };
            }
            "bloom" => self.bloom = one(command, arguments, "a bloom strength")?.max(0.0),
            "env" => {
                self.environment =
                    one(command, arguments, "an environment light multiplier")?.max(0.0);
            }
            "sky" => self.sky = one(command, arguments, "a sky brightness multiplier")?.max(0.0),
            "shadows" => self.shadows = switch(command, arguments)?,
            "fog" => self.fog = one(command, arguments, "a fog density")?.max(0.0),
            "glow" => self.glow = one(command, arguments, "a light marker glow")?.max(0.0),
            "speed" => {
                self.speed = one(
                    command,
                    arguments,
                    "an animation speed, 0 freezes the scene",
                )?;
            }
            _ => {
                return Err(ZenithError::UnknownCommand {
                    scene: crate::ForgeScene::NAME,
                    command: command.to_owned(),
                });
            }
        }
        Ok(change)
    }

    pub fn apply(&self, pbr: &mut PbrScene, post: &mut PostLook) {
        pbr.sun.direction = sun_direction(self.sun.0, self.sun.1);
        pbr.sun.color = Vec3::new(1.0, 0.56, 0.28);
        pbr.sun.illuminance = self.sunlight;
        pbr.sun.shadows = self.shadows;
        pbr.environment.diffuse = self.environment;
        pbr.environment.specular = self.environment;
        pbr.environment.sky = self.sky;
        pbr.environment.rotation = 0.0;
        pbr.fog.color = Vec3::new(0.006, 0.008, 0.017);
        pbr.fog.density = self.fog;
        pbr.fog.height_falloff = 0.06;
        pbr.fog.height = 0.0;
        pbr.fog.max_opacity = 0.92;
        pbr.fog.start = 6.0;
        pbr.fog.scatter = 0.12;
        pbr.fog.scatter_power = 5.0;
        pbr.fog.sky = 0.35;
        post.finish.exposure = self.exposure;
        post.finish.tonemapper = self.tonemapper;
        post.finish.bloom_strength = self.bloom;
        post.dof.f_stop = self.f_stop;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_validate_their_arguments() {
        let mut look = Look::default();
        assert_eq!(look.command("lights", &[64.0]).unwrap(), Change::default());
        assert_eq!(look.lights, 64);
        assert!(look.command("lights", &[2048.0]).is_err());
        assert!(look.command("lights", &[1.5]).is_err());
        let change = look.command("instances", &[500.0]).unwrap();
        assert!(change.instances);
        assert_eq!(look.instances, 500);
        let change = look.command("view", &[2.0, 3.0]).unwrap();
        assert_eq!(change.view, Some((VIEWS[2], 3.0)));
        assert!(look.command("view", &[5.0]).is_err());
        assert!(look.command("taa", &[0.0]).unwrap().rebuild);
        assert!(!look.taa);
        assert!(look.command("taa", &[0.5]).is_err());
        look.command("focus", &[3.5]).unwrap();
        assert_eq!(look.focus, Some(3.5));
        look.command("focus", &[0.0]).unwrap();
        assert_eq!(look.focus, None);
        assert!(look.command("sun", &[10.0, 95.0]).is_err());
        assert!(look.command("fov", &[2.0]).is_err());
        assert!(matches!(
            look.command("warp", &[]),
            Err(ZenithError::UnknownCommand { .. })
        ));
    }

    #[test]
    fn shots_turn_depth_of_field_on_and_validate_the_index() {
        let mut look = Look {
            dof: false,
            ..Look::default()
        };
        let change = look.command("shot", &[3.0]).unwrap();
        assert_eq!(change.shot, Some((3, false)));
        assert!(change.rebuild && look.dof);
        let change = look.command("shot", &[0.0, 1.0]).unwrap();
        assert_eq!(change.shot, Some((0, true)));
        assert!(!change.rebuild);
        assert!(look.command("shot", &[6.0]).is_err());
        assert!(look.command("shot", &[1.0, 2.0]).is_err());
    }

    #[test]
    fn sun_angles_point_toward_the_light() {
        let overhead = sun_direction(0.0, 90.0);
        assert!((overhead - Vec3::Y).length() < 1e-6);
        let east = sun_direction(90.0, 0.0);
        assert!((east - Vec3::X).length() < 1e-6);
    }

    #[test]
    fn views_sit_outside_the_hero() {
        for pose in VIEWS {
            assert!(pose.eye().y > 0.2);
            assert!(pose.eye().distance(pose.target) > 1.0);
        }
    }
}
