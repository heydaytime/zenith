use std::ops::RangeInclusive;

use glam::{DVec2, DVec3};
use zenith_core::ZenithError;
use zenith_post::Tonemapper;

use crate::camera::{GlobePose, MAX_ALTITUDE_KM, MIN_ALTITUDE_KM};
use crate::geo::latitude_longitude;
use crate::stage::{MAX_STAGE_DISTANCE, MIN_STAGE_DISTANCE, StagePose};
use crate::textures::Detail;
use crate::{Atmosphere, PlanetScene};

const MIN_BUDGET_MB: f32 = 64.0;
const MAX_BUDGET_MB: f32 = 4096.0;
const MEGABYTE: f64 = 1_048_576.0;

fn arity(
    command: &str,
    arguments: &[f32],
    counts: RangeInclusive<usize>,
    expected: &'static str,
) -> Result<(), ZenithError> {
    if counts.contains(&arguments.len()) && arguments.iter().all(|value| value.is_finite()) {
        Ok(())
    } else {
        Err(bad(command, expected))
    }
}

fn bad(command: &str, expected: &'static str) -> ZenithError {
    ZenithError::BadCommand {
        command: command.to_owned(),
        expected,
    }
}

fn degrees(value: f32) -> f64 {
    f64::from(value).to_radians()
}

fn integer(value: f32) -> Option<i32> {
    let rounded = value.round();
    ((value - rounded).abs() < 1e-6).then_some(rounded as i32)
}

fn switch(command: &str, arguments: &[f32]) -> Result<bool, ZenithError> {
    match arguments {
        [value] => match integer(*value) {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(bad(command, "one argument, 0 or 1")),
        },
        _ => Err(bad(command, "one argument, 0 or 1")),
    }
}

fn single(command: &str, arguments: &[f32], expected: &'static str) -> Result<f32, ZenithError> {
    arity(command, arguments, 1..=1, expected)?;
    Ok(arguments[0])
}

fn non_negative(command: &str, arguments: &[f32]) -> Result<f32, ZenithError> {
    bounded(command, arguments, 0.0..=f32::MAX, "one number >= 0")
}

fn bounded(
    command: &str,
    arguments: &[f32],
    range: RangeInclusive<f32>,
    expected: &'static str,
) -> Result<f32, ZenithError> {
    let value = single(command, arguments, expected)?;
    if range.contains(&value) {
        Ok(value)
    } else {
        Err(bad(command, expected))
    }
}

fn stage_pose(command: &str, arguments: &[f32]) -> Result<StagePose, ZenithError> {
    let expected = "turn, tilt radians, distance in 1.05..=100 Earth radii, center x, center y, side > 0, width > 0, height > 0 CSS pixels";
    arity(command, arguments, 8..=8, expected)?;
    let &[turn, tilt, distance, x, y, side, width, height] = arguments else {
        return Err(bad(command, expected));
    };
    let distances = MIN_STAGE_DISTANCE as f32..=MAX_STAGE_DISTANCE as f32;
    if !distances.contains(&distance) || side <= 0.0 || width <= 0.0 || height <= 0.0 {
        return Err(bad(command, expected));
    }
    Ok(StagePose {
        turn: f64::from(turn),
        tilt: f64::from(tilt),
        distance: f64::from(distance),
        center: DVec2::new(f64::from(x), f64::from(y)),
        side: f64::from(side),
        size: DVec2::new(f64::from(width), f64::from(height)),
    })
}

fn sun_view(command: &str, arguments: &[f32]) -> Result<DVec3, ZenithError> {
    let expected = "x, y, z toward the sun in view space, not all zero";
    arity(command, arguments, 3..=3, expected)?;
    let direction = DVec3::new(
        f64::from(arguments[0]),
        f64::from(arguments[1]),
        f64::from(arguments[2]),
    );
    direction
        .try_normalize()
        .ok_or_else(|| bad(command, expected))
}

impl PlanetScene {
    fn requested_pose(&self, command: &str, arguments: &[f32]) -> Result<GlobePose, ZenithError> {
        let current = self.camera.pose;
        let expected = "latitude in -90..=90, longitude, altitude km in 350..=60000";
        let [latitude, longitude, altitude, rest @ ..] = arguments else {
            return Err(bad(command, expected));
        };
        let altitudes = MIN_ALTITUDE_KM as f32..=MAX_ALTITUDE_KM as f32;
        if !(-90.0..=90.0).contains(latitude) || !altitudes.contains(altitude) {
            return Err(bad(command, expected));
        }
        let pose = GlobePose {
            latitude: degrees(*latitude),
            longitude: degrees(*longitude),
            altitude: f64::from(*altitude),
            heading: rest
                .first()
                .map_or(current.heading, |heading| degrees(*heading)),
            tilt: 0.0,
            roll: rest.get(2).map_or(0.0, |roll| degrees(*roll)),
        };
        Ok(match rest.get(1) {
            Some(pitch) => pose.with_pitch(degrees(*pitch)),
            None => pose,
        })
    }

    pub(crate) fn run_command(
        &mut self,
        command: &str,
        arguments: &[f32],
    ) -> Result<(), ZenithError> {
        let look = &mut self.look;
        match command {
            "view" => {
                arity(
                    command,
                    arguments,
                    3..=6,
                    "latitude, longitude, altitude km[, heading, pitch, roll degrees]",
                )?;
                let pose = self.requested_pose(command, arguments)?;
                self.stage = None;
                self.camera.jump(pose);
                self.exposure.snap();
                self.history.reset();
                self.graph.pass_mut(self.taa)?.reset();
            }
            "fly" => {
                let expected =
                    "latitude, longitude, altitude km, seconds > 0[, heading, pitch, roll degrees]";
                arity(command, arguments, 4..=7, expected)?;
                let [latitude, longitude, altitude, seconds, rest @ ..] = arguments else {
                    return Err(bad(command, expected));
                };
                if *seconds <= 0.0 {
                    return Err(bad(command, expected));
                }
                let mut target = [*latitude, *longitude, *altitude, 0.0, 0.0, 0.0];
                target[3..3 + rest.len()].copy_from_slice(rest);
                let pose = self.requested_pose(command, &target[..3 + rest.len()])?;
                self.stage = None;
                self.camera.fly_to(pose, f64::from(*seconds));
            }
            "sun" => {
                arity(
                    command,
                    arguments,
                    2..=2,
                    "subsolar latitude, longitude degrees",
                )?;
                if !(-90.0..=90.0).contains(&arguments[0]) {
                    return Err(bad(
                        command,
                        "subsolar latitude in -90..=90, longitude degrees",
                    ));
                }
                self.sun
                    .set_subsolar(degrees(arguments[0]), degrees(arguments[1]));
                self.exposure.snap();
            }
            "utc" => {
                arity(command, arguments, 2..=2, "hours, day of year")?;
                self.sun
                    .set_time(f64::from(arguments[0]), f64::from(arguments[1]));
                self.exposure.snap();
            }
            "timelapse" => {
                let rate = single(command, arguments, "hours per second")?;
                self.sun.set_timelapse(f64::from(rate));
            }
            "stage" => {
                let pose = stage_pose(command, arguments)?;
                if self.stage.replace(pose).is_none() {
                    self.history.reset();
                    self.graph.pass_mut(self.taa)?.reset();
                }
            }
            "sun_view" => self.sun_view = sun_view(command, arguments)?,
            "sky" => look.space = switch(command, arguments)?,
            "halo" => {
                let expected = "strength >= 0, opacity >= 0, tint in 0..=1";
                arity(command, arguments, 3..=3, expected)?;
                let &[strength, opacity, tint] = arguments else {
                    return Err(bad(command, expected));
                };
                if strength < 0.0 || opacity < 0.0 || !(0.0..=1.0).contains(&tint) {
                    return Err(bad(command, expected));
                }
                look.halo = [strength, opacity, tint];
            }
            "clouds" => {
                look.cloud_fade = bounded(command, arguments, 0.0..=1.0, "opacity in 0..=1")?;
            }
            "tiles" => look.tiles = switch(command, arguments)?,
            "drift" => self.camera.drift = switch(command, arguments)?,
            "detail" => {
                let high = switch(command, arguments)?;
                self.textures
                    .set_detail(if high { Detail::High } else { Detail::Low });
            }
            "imagery" => self.world.stream.set_enabled(switch(command, arguments)?),
            "budget" => {
                let megabytes = bounded(
                    command,
                    arguments,
                    MIN_BUDGET_MB..=MAX_BUDGET_MB,
                    "megabytes in 64..=4096",
                )?;
                self.world
                    .stream
                    .set_budget((f64::from(megabytes) * MEGABYTE) as u64);
            }
            "exposure" => {
                self.exposure.compensation_ev = f64::from(single(command, arguments, "EV")?);
            }
            "autoexposure" => {
                self.exposure.automatic = switch(command, arguments)?;
                self.exposure.snap();
            }
            "fov" => {
                let fov = bounded(
                    command,
                    arguments,
                    5.0..=120.0,
                    "vertical degrees in 5..=120",
                )?;
                self.camera.fov_y = degrees(fov);
            }
            "tonemap" => {
                let expected = "0 (AgX) or 1 (PBR Neutral)";
                let curve = match integer(single(command, arguments, expected)?) {
                    Some(0) => Tonemapper::AgX,
                    Some(1) => Tonemapper::PbrNeutral,
                    _ => return Err(bad(command, expected)),
                };
                self.world.finish.tonemapper = curve;
            }
            "bloom" => {
                self.world.finish.bloom_strength = non_negative(command, arguments)?;
            }
            "haze" => {
                let scale = non_negative(command, arguments)?;
                self.atmosphere.mie_scattering = Atmosphere::EARTH.mie_scattering * scale;
                self.atmosphere.mie_absorption = Atmosphere::EARTH.mie_absorption * scale;
            }
            "sunlight" => look.sun_intensity = non_negative(command, arguments)?,
            "sundisc" => look.sun_disc = non_negative(command, arguments)?,
            "relief" => look.relief = non_negative(command, arguments)?,
            "wind" => look.wind = non_negative(command, arguments)?,
            "shallow" => look.shallow = non_negative(command, arguments)?,
            "cities" => look.cities = non_negative(command, arguments)?,
            "nightglow" => look.night_ambient = non_negative(command, arguments)?,
            "cloudopacity" => look.cloud_opacity = non_negative(command, arguments)?,
            "cloudaltitude" => {
                look.cloud_altitude = bounded(command, arguments, 0.0..=30.0, "km in 0..=30")?;
            }
            "cloudshadow" => {
                look.cloud_shadow = bounded(command, arguments, 0.0..=1.0, "one number in 0..=1")?;
            }
            "stars" => look.stars = non_negative(command, arguments)?,
            "milkyway" => look.milky_way = non_negative(command, arguments)?,
            "airglow" => look.airglow = non_negative(command, arguments)?,
            _ => {
                return Err(ZenithError::UnknownCommand {
                    scene: Self::NAME,
                    command: command.to_owned(),
                });
            }
        }
        Ok(())
    }

    pub(crate) fn run_query(&self, query: &str, values: &mut [f32]) -> Result<usize, ZenithError> {
        let mut answer = [0.0_f32; 14];
        let count = match query {
            "camera" => {
                let pose = &self.camera.pose;
                answer[..5].copy_from_slice(&[
                    pose.latitude.to_degrees() as f32,
                    pose.longitude.to_degrees() as f32,
                    pose.altitude as f32,
                    pose.heading.to_degrees() as f32,
                    pose.pitch().to_degrees() as f32,
                ]);
                5
            }
            "cursor" => {
                let frame = self.frame();
                let point = self
                    .camera
                    .pointer()
                    .and_then(|pixel| frame.globe_point(pixel, self.extent));
                let (latitude, longitude) = point.map_or((f64::NAN, f64::NAN), latitude_longitude);
                answer[..2].copy_from_slice(&[
                    latitude.to_degrees() as f32,
                    longitude.to_degrees() as f32,
                ]);
                2
            }
            "sun" => {
                let (latitude, longitude) = self.sun.subsolar();
                answer[..4].copy_from_slice(&[
                    latitude.to_degrees() as f32,
                    longitude.to_degrees() as f32,
                    self.sun.utc_hours() as f32,
                    self.sun.day_of_year() as f32,
                ]);
                4
            }
            "exposure" => {
                answer[..2]
                    .copy_from_slice(&[self.exposure_value, self.exposure.value().log2() as f32]);
                2
            }
            "stream" => {
                answer = self.world.stream.query();
                answer.len()
            }
            _ => {
                return Err(ZenithError::UnknownQuery {
                    scene: Self::NAME,
                    query: query.to_owned(),
                });
            }
        };
        let written = count.min(values.len());
        values[..written].copy_from_slice(&answer[..written]);
        Ok(written)
    }
}
