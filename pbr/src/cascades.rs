use zenith_core::glam::{Mat4, Quat, Vec3};

pub const CASCADES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowSettings {
    pub distance: f32,
    pub first_split_near: f32,
    pub split_lambda: f32,
    pub map_size: u32,
    pub caster_reach: f32,
    pub softness: f32,
    pub blend: f32,
}

impl Default for ShadowSettings {
    fn default() -> Self {
        Self {
            distance: 60.0,
            first_split_near: 0.1,
            split_lambda: 0.82,
            map_size: 2048,
            caster_reach: 120.0,
            softness: 0.035,
            blend: 0.12,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    pub position: Vec3,
    pub rotation: Quat,
    pub fov_y: f32,
    pub aspect: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cascade {
    pub view_proj: Mat4,
    pub near: f32,
    pub far: f32,
    pub center: Vec3,
    pub radius: f32,
    pub texel: f32,
}

impl Default for Cascade {
    fn default() -> Self {
        Self {
            view_proj: Mat4::IDENTITY,
            near: 0.0,
            far: 0.0,
            center: Vec3::ZERO,
            radius: 0.0,
            texel: 0.0,
        }
    }
}

pub fn split_distances(near: f32, far: f32, lambda: f32) -> [f32; CASCADES + 1] {
    std::array::from_fn(|index| {
        let t = index as f32 / CASCADES as f32;
        let logarithmic = near * (far / near).powf(t);
        let uniform = near + (far - near) * t;
        uniform + (logarithmic - uniform) * lambda
    })
}

fn slice_sphere(near: f32, far: f32, corner_slope_squared: f32) -> (f32, f32) {
    let center = (f32::midpoint(near, far) * (1.0 + corner_slope_squared)).min(far);
    let to_near = (center - near).powi(2) + near * near * corner_slope_squared;
    let to_far = (far - center).powi(2) + far * far * corner_slope_squared;
    (center, to_near.max(to_far).sqrt())
}

fn light_basis(toward_light: Vec3) -> Mat4 {
    let forward = -toward_light.normalize();
    let up = if forward.y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    zenith_core::glam::camera::rh::view::look_to_mat4(Vec3::ZERO, forward, up)
}

pub fn fit(
    camera: &CameraView,
    toward_light: Vec3,
    settings: &ShadowSettings,
) -> [Cascade; CASCADES] {
    let splits = split_distances(
        settings.first_split_near,
        settings.distance,
        settings.split_lambda,
    );
    let tan_y = (camera.fov_y * 0.5).tan();
    let tan_x = tan_y * camera.aspect;
    let slope_squared = tan_x * tan_x + tan_y * tan_y;
    let forward = camera.rotation * Vec3::NEG_Z;
    let light_view = light_basis(toward_light);
    let size = settings.map_size.max(1) as f32;
    std::array::from_fn(|index| {
        let (near, far) = (splits[index], splits[index + 1]);
        let (along, radius) = slice_sphere(near, far, slope_squared);
        let radius = (radius * 16.0).ceil() / 16.0;
        let texel = 2.0 * radius / size;
        let center = camera.position + forward * along;
        let local = light_view.transform_point3(center);
        let snapped_x = (local.x / texel).round() * texel;
        let snapped_y = (local.y / texel).round() * texel;
        let depth = -local.z;
        let projection = zenith_core::glam::camera::rh::proj::directx::orthographic(
            snapped_x - radius,
            snapped_x + radius,
            snapped_y - radius,
            snapped_y + radius,
            depth + radius,
            depth - radius - settings.caster_reach,
        );
        Cascade {
            view_proj: projection * light_view,
            near,
            far,
            center,
            radius,
            texel,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_core::glam::Vec4;

    fn camera(position: Vec3) -> CameraView {
        let rotation = Quat::from_rotation_y(0.7) * Quat::from_rotation_x(-0.3);
        CameraView {
            position,
            rotation,
            fov_y: 45.0_f32.to_radians(),
            aspect: 16.0 / 9.0,
        }
    }

    fn sun() -> Vec3 {
        Vec3::new(-0.4, 0.8, 0.35).normalize()
    }

    #[test]
    fn splits_grow_from_near_to_the_shadow_distance() {
        let splits = split_distances(0.1, 60.0, 0.82);
        assert!((splits[0] - 0.1).abs() < 1.0e-6);
        assert!((splits[CASCADES] - 60.0).abs() < 1.0e-4);
        assert!(splits.windows(2).all(|pair| pair[1] > pair[0] * 1.5));
    }

    #[test]
    fn each_cascade_contains_its_whole_frustum_slice() {
        let view = camera(Vec3::new(3.0, 2.0, 9.0));
        let settings = ShadowSettings::default();
        let cascades = fit(&view, sun(), &settings);
        let tan_y = (view.fov_y * 0.5).tan();
        let tan_x = tan_y * view.aspect;
        for cascade in &cascades {
            for depth in [cascade.near, cascade.far] {
                for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    let local = Vec3::new(sx * tan_x * depth, sy * tan_y * depth, -depth);
                    let world = view.position + view.rotation * local;
                    let clip = cascade.view_proj * world.extend(1.0);
                    assert!(clip.x.abs() <= 1.0 && clip.y.abs() <= 1.0, "{clip:?}");
                    assert!(clip.z > 0.0 && clip.z < 1.0, "{clip:?}");
                }
            }
        }
        let caster = cascades[0].center + sun() * (cascades[0].radius + 100.0);
        let clip = cascades[0].view_proj * caster.extend(1.0);
        assert!(
            clip.z > 0.0 && clip.z <= 1.0,
            "casters toward the light fit: {clip:?}"
        );
    }

    #[test]
    fn cascades_snap_to_texels_so_shadows_do_not_crawl() {
        let settings = ShadowSettings::default();
        let fixed = Vec4::new(1.3, 0.2, -2.7, 1.0);
        let texel_phase = |position: Vec3, index: usize| {
            let cascade = fit(&camera(position), sun(), &settings)[index];
            let clip = cascade.view_proj * fixed;
            let texels = (clip.truncate().truncate() * 0.5 + 0.5) * settings.map_size as f32;
            texels - texels.round()
        };
        for index in 0..CASCADES {
            let before = texel_phase(Vec3::new(3.0, 2.0, 9.0), index);
            let after = texel_phase(Vec3::new(3.0137, 2.004, 8.991), index);
            assert!(
                before.distance(after) < 2.0e-2,
                "cascade {index}: {before} vs {after}"
            );
        }
        let radii =
            |position| fit(&camera(position), sun(), &settings).map(|cascade| cascade.radius);
        assert_eq!(radii(Vec3::ZERO), radii(Vec3::new(5.0, 1.0, -3.0)));
    }
}
