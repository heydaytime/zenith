use zenith_core::glam::{Mat4, Vec4};

use crate::pack::Sphere;

const PLANES: usize = 6;
const NEAR: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frustum {
    planes: [Vec4; PLANES],
    count: usize,
}

fn normalized(plane: Vec4) -> Vec4 {
    let length = plane.truncate().length();
    if length < 1.0e-12 {
        Vec4::new(0.0, 0.0, 0.0, 1.0)
    } else {
        plane / length
    }
}

impl Frustum {
    pub fn from_view_proj(view_proj: &Mat4) -> Self {
        let [r0, r1, r2, r3] = [0, 1, 2, 3].map(|row| view_proj.row(row));
        Self {
            planes: [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r3 - r2, r2].map(normalized),
            count: PLANES,
        }
    }

    pub fn shadow_volume(view_proj: &Mat4) -> Self {
        let full = Self::from_view_proj(view_proj);
        let mut planes = full.planes;
        planes.swap(NEAR, PLANES - 1);
        Self {
            planes,
            count: PLANES - 1,
        }
    }

    pub fn contains(&self, sphere: &Sphere) -> bool {
        let center = sphere.center.extend(1.0);
        self.planes[..self.count]
            .iter()
            .all(|plane| plane.dot(center) >= -sphere.radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_core::glam::{UVec2, Vec3};

    #[test]
    fn camera_frustum_keeps_visible_and_rejects_hidden_spheres() {
        let camera =
            zenith_core::camera::Camera::look_at(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
        let extent = UVec2::new(1600, 900);
        let frustum = Frustum::from_view_proj(&(camera.projection(extent) * camera.view()));
        let sphere = |x, y, z, radius| Sphere {
            center: Vec3::new(x, y, z),
            radius,
        };
        assert!(frustum.contains(&sphere(0.0, 0.0, 0.0, 1.0)));
        assert!(frustum.contains(&sphere(0.0, 0.0, -5000.0, 1.0)));
        assert!(!frustum.contains(&sphere(0.0, 0.0, 12.0, 1.0)));
        assert!(!frustum.contains(&sphere(40.0, 0.0, 0.0, 1.0)));
        assert!(frustum.contains(&sphere(40.0, 0.0, 0.0, 35.0)));
    }

    #[test]
    fn shadow_volume_ignores_the_plane_toward_the_light() {
        let projection = zenith_core::glam::camera::rh::proj::directx::orthographic(
            -1.0, 1.0, -1.0, 1.0, 10.0, 0.0,
        );
        let volume = Frustum::shadow_volume(&projection);
        let at = |z| Sphere {
            center: Vec3::new(0.0, 0.0, z),
            radius: 0.1,
        };
        assert!(volume.contains(&at(-5.0)));
        assert!(volume.contains(&at(30.0)));
        assert!(!volume.contains(&at(-30.0)));
    }
}
