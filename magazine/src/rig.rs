use zenith_core::glam::{Quat, Vec3};

pub const UNIT_METERS: f32 = 0.28;
pub const KEY_HOME: Vec3 = Vec3::new(-1.6, 3.2, 1.8);
pub const KICKER_HOME: Vec3 = Vec3::new(0.8, 1.2, -3.0);
pub const FILL_HOME: Vec3 = Vec3::new(1.4, 1.0, 2.0);
const KEY_POWER: f32 = 15.0 * std::f32::consts::PI;
const KICKER_IRRADIANCE: f32 = 0.9;
const FILL_IRRADIANCE: f32 = 0.22;
const OVERHEAD_RADIANCE: f32 = 0.035;
const AMBIENT_RADIANCE: f32 = 0.006;
const POOL_INNER_DEGREES: f32 = 18.0;
const POOL_OUTER_DEGREES: f32 = 42.0;
const TABLE_BOUNCE: f32 = 0.15;
const POOL_FLOOR: f32 = 0.45;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rig {
    pub key: f32,
    pub key_size: f32,
    pub fill: f32,
    pub kicker: f32,
    pub environment: f32,
    pub rotation: f32,
}

impl Default for Rig {
    fn default() -> Self {
        Self {
            key: 1.0,
            key_size: 0.6,
            fill: 1.0,
            kicker: 1.0,
            environment: 1.0,
            rotation: 0.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Softbox {
    pub center: [f32; 4],
    pub right: [f32; 4],
    pub up: [f32; 4],
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Studio {
    pub boxes: [Softbox; 4],
    pub ambient: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lights {
    pub key_position: Vec3,
    pub key_axis: Vec3,
    pub key_color: Vec3,
    pub cos_inner: f32,
    pub cos_outer: f32,
    pub pool_floor: f32,
    pub fill: Vec3,
    pub fill_irradiance: f32,
    pub kicker: Vec3,
    pub kicker_irradiance: f32,
}

fn softbox(
    direction: Vec3,
    half_width: f32,
    half_height: f32,
    radiance: Vec3,
    softness: f32,
) -> Softbox {
    let center = direction.normalize();
    let helper = if center.y.abs() > 0.95 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let right = helper.cross(center).normalize();
    let up = center.cross(right);
    Softbox {
        center: center.extend(1.0).to_array(),
        right: right.extend(half_width).to_array(),
        up: up.extend(half_height).to_array(),
        color: radiance.extend(softness).to_array(),
    }
}

impl Rig {
    fn turn(&self) -> Quat {
        Quat::from_rotation_y(self.rotation)
    }

    pub fn lights(&self) -> Lights {
        let turn = self.turn();
        let key_position = turn * KEY_HOME;
        Lights {
            key_position,
            key_axis: -key_position.normalize(),
            key_color: Vec3::new(1.0, 0.97, 0.92) * KEY_POWER * self.key,
            cos_inner: POOL_INNER_DEGREES.to_radians().cos(),
            cos_outer: POOL_OUTER_DEGREES.to_radians().cos(),
            pool_floor: POOL_FLOOR,
            fill: (turn * FILL_HOME).normalize(),
            fill_irradiance: FILL_IRRADIANCE * self.fill,
            kicker: (turn * KICKER_HOME).normalize(),
            kicker_irradiance: KICKER_IRRADIANCE * self.kicker,
        }
    }

    pub fn key_distance(&self) -> f32 {
        KEY_HOME.length()
    }

    pub fn studio(&self) -> Studio {
        let distance = self.key_distance();
        let width = self.key_size.max(0.01);
        let height = width * 0.75;
        let key_radiance = Vec3::new(1.0, 0.97, 0.92) * KEY_POWER * self.key / (width * height);
        let kicker_half = (0.3, 0.05);
        let kicker_radiance = Vec3::new(0.92, 0.95, 1.0) * KICKER_IRRADIANCE * self.kicker
            / (4.0 * kicker_half.0 * kicker_half.1);
        let fill_radiance =
            Vec3::new(0.95, 0.97, 1.0) * FILL_IRRADIANCE * self.fill / (4.0 * 0.5 * 0.5);
        Studio {
            boxes: [
                softbox(
                    KEY_HOME,
                    0.5 * width / distance,
                    0.5 * height / distance,
                    key_radiance,
                    0.12,
                ),
                softbox(
                    KICKER_HOME,
                    kicker_half.0,
                    kicker_half.1,
                    kicker_radiance,
                    0.2,
                ),
                softbox(FILL_HOME, 0.5, 0.5, fill_radiance, 0.4),
                softbox(Vec3::Y, 1.1, 1.1, Vec3::splat(OVERHEAD_RADIANCE), 0.6),
            ],
            ambient: Vec3::splat(AMBIENT_RADIANCE).extend(0.0).to_array(),
        }
    }

    pub fn table_irradiance(&self) -> f32 {
        let lights = self.lights();
        let distance = lights.key_position.length();
        let key = lights.key_color.x * lights.key_position.y / (distance * distance * distance);
        key + TABLE_BOUNCE
            * (lights.fill_irradiance * lights.fill.y.max(0.0)
                + lights.kicker_irradiance * lights.kicker.y.max(0.0))
    }

    pub fn penumbra_scale(&self) -> f32 {
        self.key_size.max(0.01) / self.key_distance()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_softbox_carries_the_analytic_key_power() {
        let rig = Rig::default();
        let studio = rig.studio();
        let key = studio.boxes[0];
        let distance = rig.key_distance();
        let solid_angle = 4.0 * key.right[3] * key.up[3];
        let irradiance = key.color[0] * solid_angle;
        let analytic = rig.lights().key_color.x / (distance * distance);
        assert!(
            (irradiance - analytic).abs() / analytic < 1e-4,
            "{irradiance} {analytic}"
        );
    }
}
