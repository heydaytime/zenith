use std::f32::consts::{FRAC_PI_2, PI};

use zenith_core::ZenithError;
use zenith_core::camera::Camera;
use zenith_core::glam::camera::rh::proj::directx::orthographic;
use zenith_core::glam::camera::rh::view::look_at_mat4 as look_at;
use zenith_core::glam::{Mat4, Quat, Vec3};

use crate::book::{
    DEFAULT_LEAVES, DEFAULT_THICKNESS, HEIGHT, LeafPose, MAX_LEAVES, MAX_SKEW, MAX_THICKNESS,
    MAX_WIDTH, MIN_LEAVES, MIN_THICKNESS, MIN_WIDTH, WIDTH,
};
use crate::rig::Rig;

const DEFAULT_PAPER: Vec3 = Vec3::new(244.0 / 255.0, 240.0 / 255.0, 230.0 / 255.0);
const DEFAULT_TABLE: Vec3 = Vec3::new(36.0 / 255.0, 32.0 / 255.0, 26.0 / 255.0);
const SHADOW_MARGIN: f32 = 1.0;
const ANGLE_SLACK: f32 = 1.0e-4;
const SHADOW_DEPTH_SLACK: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_degrees: f32,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: f32,
    pub mirrored: bool,
    pub width: f32,
    pub thickness: f32,
    pub leaves: u32,
    pub cover: f32,
    pub back: f32,
    pub poses: [LeafPose; MAX_LEAVES as usize],
    pub table: Vec3,
    pub paper: Vec3,
    pub exposure: f32,
    pub rig: Rig,
    pub f_stop: f32,
    pub focus_distance: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            eye: Vec3::new(0.35, 2.1, 1.55),
            target: Vec3::new(0.0, 0.0, 0.05),
            up: Vec3::Y,
            fov_degrees: 30.0,
            position: Vec3::new(0.0, 0.5 * DEFAULT_THICKNESS, 0.0),
            rotation: Quat::from_rotation_x(-FRAC_PI_2),
            scale: 1.0,
            mirrored: false,
            width: WIDTH,
            thickness: DEFAULT_THICKNESS,
            leaves: DEFAULT_LEAVES,
            cover: 0.0,
            back: 0.0,
            poses: [LeafPose::default(); MAX_LEAVES as usize],
            table: DEFAULT_TABLE,
            paper: DEFAULT_PAPER,
            exposure: 0.0,
            rig: Rig::default(),
            f_stop: 5.6,
            focus_distance: 0.0,
        }
    }
}

pub fn read<const N: usize>(
    command: &str,
    values: &[f32],
    expected: &'static str,
) -> Result<[f32; N], ZenithError> {
    match values.get(..N) {
        Some(head) if head.iter().all(|value| value.is_finite()) => {
            let mut out = [0.0; N];
            out.copy_from_slice(head);
            Ok(out)
        }
        _ => Err(ZenithError::BadCommand {
            command: command.to_owned(),
            expected,
        }),
    }
}

fn exact<const N: usize>(
    command: &str,
    values: &[f32],
    expected: &'static str,
) -> Result<[f32; N], ZenithError> {
    if values.len() != N {
        return Err(ZenithError::BadCommand {
            command: command.to_owned(),
            expected,
        });
    }
    read::<N>(command, values, expected)
}

fn within(
    command: &str,
    value: f32,
    low: f32,
    high: f32,
    expected: &'static str,
) -> Result<f32, ZenithError> {
    if (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(ZenithError::BadCommand {
            command: command.to_owned(),
            expected,
        })
    }
}

fn opening(command: &str, value: f32, expected: &'static str) -> Result<f32, ZenithError> {
    within(command, value, -ANGLE_SLACK, PI + ANGLE_SLACK, expected)
        .map(|angle| angle.clamp(0.0, PI))
}

fn color(command: &str, values: &[f32], expected: &'static str) -> Result<Vec3, ZenithError> {
    let [r, g, b] = exact::<3>(command, values, expected)?;
    for channel in [r, g, b] {
        within(command, channel, 0.0, 1.0, expected)?;
    }
    Ok(Vec3::new(r, g, b))
}

impl Look {
    pub fn camera(&self) -> Camera {
        let mut camera = Camera::look_at(self.eye, self.target, self.up);
        camera.fov_y = self.fov_degrees.to_radians();
        camera.near = 0.02;
        camera
    }

    pub fn model(&self) -> Mat4 {
        let placed = Mat4::from_scale_rotation_translation(
            Vec3::splat(self.scale),
            self.rotation,
            self.position,
        );
        if self.mirrored {
            placed * Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0))
        } else {
            placed
        }
    }

    pub fn shadow_frame(&self, model: Mat4, size: u32, filter: f32) -> (Mat4, f32, f32) {
        let pivot = model.transform_point3(Vec3::new(-0.5 * self.width, 0.0, 0.0));
        let reach = (self.width + self.thickness).hypot(0.5 * HEIGHT);
        let radius = reach * self.scale.abs() / (1.0 - 2.0 * filter);
        let toward = self.rig.lights().key_position.normalize();
        let up = if toward.y.abs() > 0.99 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let orient = look_at(Vec3::ZERO, -toward, up);
        let texel = 2.0 * radius / size as f32;
        let mut aligned = orient.transform_point3(pivot);
        aligned.x = (aligned.x / texel).round() * texel;
        aligned.y = (aligned.y / texel).round() * texel;
        let center = orient.inverse().transform_point3(aligned);
        let view = look_at(center + toward * (radius + SHADOW_MARGIN), center, up);
        let far = 2.0 * radius + SHADOW_MARGIN + SHADOW_DEPTH_SLACK;
        let near = 0.01;
        let projection = orthographic(-radius, radius, -radius, radius, near, far);
        (projection * view, 2.0 * radius, far - near)
    }

    pub fn command(&mut self, command: &str, values: &[f32]) -> Result<bool, ZenithError> {
        match command {
            "camera" => {
                const EXPECTED: &str = "eye x, y, z, target x, y, z, optionally up x, y, z, then the vertical field of view in degrees";
                let bad = || ZenithError::BadCommand {
                    command: command.to_owned(),
                    expected: EXPECTED,
                };
                if values.iter().any(|value| !value.is_finite()) {
                    return Err(bad());
                }
                let (eye, target, up, fov) = match *values {
                    [ex, ey, ez, tx, ty, tz, fov] => {
                        (Vec3::new(ex, ey, ez), Vec3::new(tx, ty, tz), Vec3::Y, fov)
                    }
                    [ex, ey, ez, tx, ty, tz, ux, uy, uz, fov] => (
                        Vec3::new(ex, ey, ez),
                        Vec3::new(tx, ty, tz),
                        Vec3::new(ux, uy, uz),
                        fov,
                    ),
                    _ => return Err(bad()),
                };
                let forward = target - eye;
                if forward.length_squared() < 1.0e-12
                    || forward.cross(up).length_squared() < 1.0e-12
                {
                    return Err(bad());
                }
                self.fov_degrees = within(command, fov, 1.0, 150.0, EXPECTED)?;
                self.eye = eye;
                self.target = target;
                self.up = up.normalize();
            }
            "book" => {
                const EXPECTED: &str =
                    "position x, y, z, rotation quaternion x, y, z, w, uniform scale above 0";
                let [px, py, pz, qx, qy, qz, qw, scale] = exact::<8>(command, values, EXPECTED)?;
                let rotation = Quat::from_xyzw(qx, qy, qz, qw);
                if rotation.length_squared() < 1.0e-12 || scale <= 0.0 {
                    return Err(ZenithError::BadCommand {
                        command: command.to_owned(),
                        expected: EXPECTED,
                    });
                }
                self.position = Vec3::new(px, py, pz);
                self.rotation = rotation.normalize();
                self.scale = scale;
            }
            "binding" => {
                let [binding] = exact::<1>(
                    command,
                    values,
                    "0 for the spine on the left, 1 for the spine on the right",
                )?;
                self.mirrored = match binding {
                    0.0 => false,
                    1.0 => true,
                    _ => {
                        return Err(ZenithError::BadCommand {
                            command: command.to_owned(),
                            expected: "0 for the spine on the left, 1 for the spine on the right",
                        });
                    }
                };
                return Ok(true);
            }
            "format" => {
                const EXPECTED: &str = "the cover's width, 0.5 to 1 of its height";
                let [width] = exact::<1>(command, values, EXPECTED)?;
                self.width = within(command, width, MIN_WIDTH, MAX_WIDTH, EXPECTED)?;
            }
            "thickness" => {
                const EXPECTED: &str = "the closed thickness, 0.01 to 0.2 of the cover height";
                let [thickness] = exact::<1>(command, values, EXPECTED)?;
                self.thickness =
                    within(command, thickness, MIN_THICKNESS, MAX_THICKNESS, EXPECTED)?;
            }
            "leaves" => {
                const EXPECTED: &str = "a whole number of turning leaves, 2 to 64";
                let [leaves] = exact::<1>(command, values, EXPECTED)?;
                let leaves = within(
                    command,
                    leaves,
                    MIN_LEAVES as f32,
                    MAX_LEAVES as f32,
                    EXPECTED,
                )?;
                if leaves.fract() != 0.0 {
                    return Err(ZenithError::BadCommand {
                        command: command.to_owned(),
                        expected: EXPECTED,
                    });
                }
                self.leaves = leaves as u32;
                return Ok(true);
            }
            "cover" => {
                const EXPECTED: &str = "the front cover's opening angle in radians, 0 to pi";
                let [angle] = exact::<1>(command, values, EXPECTED)?;
                self.cover = opening(command, angle, EXPECTED)?;
            }
            "back" => {
                const EXPECTED: &str = "the back cover's closing angle in radians, 0 to pi";
                let [angle] = exact::<1>(command, values, EXPECTED)?;
                self.back = opening(command, angle, EXPECTED)?;
            }
            "leaf" => self.leaf(command, values)?,
            "table" => self.table = color(command, values, "sRGB red, green, blue, 0 to 1")?,
            "paper" => self.paper = color(command, values, "sRGB red, green, blue, 0 to 1")?,
            "exposure" => {
                let [stops] = exact::<1>(command, values, "exposure in stops")?;
                self.exposure =
                    within(command, stops, -16.0, 16.0, "exposure in stops, -16 to 16")?;
            }
            "key" => {
                const EXPECTED: &str = "key intensity 0 to 16 and optionally its size 0.05 to 4";
                let [intensity] = read::<1>(command, values, EXPECTED)?;
                self.rig.key = within(command, intensity, 0.0, 16.0, EXPECTED)?;
                match values {
                    [_] => {}
                    [_, size] => self.rig.key_size = within(command, *size, 0.05, 4.0, EXPECTED)?,
                    _ => {
                        return Err(ZenithError::BadCommand {
                            command: command.to_owned(),
                            expected: EXPECTED,
                        });
                    }
                }
            }
            "fill" => {
                let [intensity] = exact::<1>(command, values, "fill intensity, 0 to 16")?;
                self.rig.fill = within(command, intensity, 0.0, 16.0, "fill intensity, 0 to 16")?;
            }
            "kicker" => {
                let [intensity] = exact::<1>(command, values, "kicker intensity, 0 to 16")?;
                self.rig.kicker =
                    within(command, intensity, 0.0, 16.0, "kicker intensity, 0 to 16")?;
            }
            "env" => {
                const EXPECTED: &str =
                    "environment intensity 0 to 16 and optionally the rig's rotation in degrees";
                let [intensity] = read::<1>(command, values, EXPECTED)?;
                self.rig.environment = within(command, intensity, 0.0, 16.0, EXPECTED)?;
                match values {
                    [_] => {}
                    [_, degrees] => self.rig.rotation = degrees.to_radians(),
                    _ => {
                        return Err(ZenithError::BadCommand {
                            command: command.to_owned(),
                            expected: EXPECTED,
                        });
                    }
                }
            }
            "focus" => {
                const EXPECTED: &str = "f-stop (0 turns depth of field off) and optionally the focus distance (0 or less focuses automatically)";
                let [f_stop] = read::<1>(command, values, EXPECTED)?;
                self.f_stop = within(command, f_stop, 0.0, 64.0, EXPECTED)?;
                match values {
                    [_] => {}
                    [_, distance] => self.focus_distance = distance.max(0.0),
                    _ => {
                        return Err(ZenithError::BadCommand {
                            command: command.to_owned(),
                            expected: EXPECTED,
                        });
                    }
                }
            }
            _ => {
                return Err(ZenithError::UnknownCommand {
                    scene: crate::MagazineScene::NAME,
                    command: command.to_owned(),
                });
            }
        }
        Ok(false)
    }

    fn leaf(&mut self, command: &str, values: &[f32]) -> Result<(), ZenithError> {
        const EXPECTED: &str = "leaf index below the leaf count, turn 0 to pi, then optionally bend and skew in radians";
        if !(2..=4).contains(&values.len()) {
            return Err(ZenithError::BadCommand {
                command: command.to_owned(),
                expected: EXPECTED,
            });
        }
        let [index, turn] = read::<2>(command, values, EXPECTED)?;
        let bend = values.get(2).copied().unwrap_or(0.0);
        let skew = values.get(3).copied().unwrap_or(0.0);
        let index = within(command, index, 0.0, self.leaves as f32 - 1.0, EXPECTED)?;
        if index.fract() != 0.0 {
            return Err(ZenithError::BadCommand {
                command: command.to_owned(),
                expected: EXPECTED,
            });
        }
        self.poses[index as usize] = LeafPose {
            turn: opening(command, turn, EXPECTED)?,
            bend: within(command, bend, -2.0 * PI, 2.0 * PI, EXPECTED)?,
            skew: within(command, skew, -MAX_SKEW, MAX_SKEW, EXPECTED)?,
        };
        Ok(())
    }
}
