use zenith_core::glam::{Affine3A, Mat4, Vec3, Vec4};

pub fn f16_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32;
    let mantissa = bits & 0x007f_ffff;
    if exponent == 0xff {
        return sign | 0x7c00 | if mantissa == 0 { 0 } else { 0x0200 };
    }
    let half_exponent = exponent - 127 + 15;
    if half_exponent >= 0x1f {
        return sign | 0x7c00;
    }
    if half_exponent <= 0 {
        if half_exponent < -10 {
            return sign;
        }
        let full = mantissa | 0x0080_0000;
        let shift = (14 - half_exponent) as u32;
        let rounded = (full >> shift) + ((full >> (shift - 1)) & 1);
        return sign | rounded as u16;
    }
    let packed = ((half_exponent as u32) << 10 | mantissa >> 13) + ((mantissa >> 12) & 1);
    sign | packed as u16
}

pub fn srgb_encode(linear: f32) -> f32 {
    let linear = linear.clamp(0.0, 1.0);
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

pub fn unorm8(value: f32) -> u32 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u32
}

pub fn pack_unorm4(values: [f32; 4]) -> u32 {
    unorm8(values[0]) | unorm8(values[1]) << 8 | unorm8(values[2]) << 16 | unorm8(values[3]) << 24
}

pub fn affine_rows(transform: &Affine3A) -> [[f32; 4]; 3] {
    let matrix = Mat4::from(*transform);
    [0, 1, 2].map(|row| matrix.row(row).to_array())
}

pub fn max_scale(transform: &Affine3A) -> f32 {
    let linear = transform.matrix3;
    linear
        .x_axis
        .length()
        .max(linear.y_axis.length())
        .max(linear.z_axis.length())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    pub center: Vec3,
    pub radius: f32,
}

impl Sphere {
    #[must_use]
    pub fn transformed(&self, transform: &Affine3A) -> Self {
        Self {
            center: transform.transform_point3(self.center),
            radius: self.radius * max_scale(transform),
        }
    }

    pub fn to_vec4(self) -> Vec4 {
        self.center.extend(self.radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_round_trip_known_values() {
        assert_eq!(f16_bits(0.0), 0);
        assert_eq!(f16_bits(1.0), 0x3c00);
        assert_eq!(f16_bits(-2.0), 0xc000);
        assert_eq!(f16_bits(65504.0), 0x7bff);
        assert_eq!(f16_bits(1.0e6), 0x7c00);
        assert_eq!(f16_bits(0.000_061_035_156), 0x0400);
        assert_eq!(f16_bits(5.960_464_5e-8), 0x0001);
        assert_eq!(f16_bits(1.000_976_6), 0x3c01);
        assert_eq!(f16_bits(f32::NAN) & 0x7e00, 0x7e00);
    }

    #[test]
    fn unorm_packing_orders_components_like_wgsl() {
        assert_eq!(pack_unorm4([1.0, 0.0, 0.0, 0.0]), 0x0000_00ff);
        assert_eq!(pack_unorm4([0.0, 0.0, 0.0, 1.0]), 0xff00_0000);
        assert!((srgb_encode(0.5) - 0.735_356_7).abs() < 1.0e-5);
    }
}
