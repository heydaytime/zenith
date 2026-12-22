use zenith_core::glam::{Mat4, Vec3, Vec4};

pub const GRID: [u32; 3] = [16, 9, 24];
pub const CLUSTERS: u32 = GRID[0] * GRID[1] * GRID[2];
pub const LAST_SLICE_FAR: f32 = 1.0e5;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PointLight {
    pub position: [f32; 3],
    pub radius: f32,
    pub color: [f32; 3],
    pub source_radius: f32,
}

impl PointLight {
    pub fn new(position: Vec3, color: Vec3, intensity: f32, radius: f32) -> Self {
        Self {
            position: position.to_array(),
            radius,
            color: (color * intensity).to_array(),
            source_radius: 0.0,
        }
    }

    #[must_use]
    pub fn with_source_radius(self, source_radius: f32) -> Self {
        Self {
            source_radius,
            ..self
        }
    }
}

pub fn words_for(max_lights: u32) -> u32 {
    max_lights.div_ceil(32).max(1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClusterDepth {
    pub near: f32,
    pub far: f32,
}

impl Default for ClusterDepth {
    fn default() -> Self {
        Self {
            near: 0.1,
            far: 300.0,
        }
    }
}

impl ClusterDepth {
    pub fn scale_bias(self) -> (f32, f32) {
        let scale = GRID[2] as f32 / (self.far / self.near).log2();
        (scale, -self.near.log2() * scale)
    }

    pub fn slice(self, depth: f32) -> u32 {
        let (scale, bias) = self.scale_bias();
        let slice = (depth.max(self.near).log2() * scale + bias).floor();
        (slice.max(0.0) as u32).min(GRID[2] - 1)
    }

    pub fn slice_range(self, slice: u32) -> (f32, f32) {
        let at =
            |index: u32| self.near * (self.far / self.near).powf(index as f32 / GRID[2] as f32);
        let near = if slice == 0 { 0.0 } else { at(slice) };
        let far = if slice + 1 >= GRID[2] {
            LAST_SLICE_FAR
        } else {
            at(slice + 1)
        };
        (near, far)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

pub fn cluster_bounds(inv_proj: &Mat4, depth: ClusterDepth, cluster: [u32; 3]) -> Bounds {
    let [x, y, z] = cluster;
    let ndc_x = [x, x + 1].map(|edge| -1.0 + 2.0 * edge as f32 / GRID[0] as f32);
    let ndc_y = [y, y + 1].map(|edge| 1.0 - 2.0 * edge as f32 / GRID[1] as f32);
    let (near, far) = depth.slice_range(z);
    let mut bounds = Bounds {
        min: Vec3::splat(f32::MAX),
        max: Vec3::splat(f32::MIN),
    };
    for nx in ndc_x {
        for ny in ndc_y {
            let point = *inv_proj * Vec4::new(nx, ny, 1.0, 1.0);
            let ray = point.truncate() / point.w;
            let ray = ray / -ray.z;
            for distance in [near, far] {
                bounds.min = bounds.min.min(ray * distance);
                bounds.max = bounds.max.max(ray * distance);
            }
        }
    }
    bounds
}

pub fn sphere_touches(bounds: &Bounds, center: Vec3, radius: f32) -> bool {
    let closest = center.clamp(bounds.min, bounds.max);
    closest.distance_squared(center) <= radius * radius
}

pub fn reference_masks(
    inv_proj: &Mat4,
    view: &Mat4,
    depth: ClusterDepth,
    lights: &[PointLight],
    words: u32,
    radius_bias: f32,
) -> Vec<u32> {
    let mut masks = vec![0; (CLUSTERS * words) as usize];
    for z in 0..GRID[2] {
        for y in 0..GRID[1] {
            for x in 0..GRID[0] {
                let cluster = x + GRID[0] * (y + GRID[1] * z);
                let bounds = cluster_bounds(inv_proj, depth, [x, y, z]);
                for (index, light) in lights.iter().enumerate() {
                    let center = view.transform_point3(Vec3::from(light.position));
                    if sphere_touches(&bounds, center, light.radius + radius_bias) {
                        let slot = (cluster * words) as usize + index / 32;
                        masks[slot] |= 1 << (index % 32);
                    }
                }
            }
        }
    }
    masks
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_core::camera::Camera;
    use zenith_core::glam::UVec2;

    #[test]
    fn slices_are_exponential_and_cover_every_depth() {
        let depth = ClusterDepth::default();
        assert_eq!(depth.slice(0.01), 0);
        assert_eq!(depth.slice(1.0e4), GRID[2] - 1);
        for slice in 0..GRID[2] {
            let (near, far) = depth.slice_range(slice);
            let middle = if slice == 0 {
                depth.near * 0.5
            } else {
                (near * far.min(depth.far)).sqrt()
            };
            assert_eq!(depth.slice(middle), slice, "slice {slice} [{near}, {far}]");
        }
        let (_, first_far) = depth.slice_range(0);
        let (_, second_far) = depth.slice_range(1);
        assert!(
            ((second_far / first_far) - (depth.far / depth.near).powf(1.0 / 24.0)).abs() < 1.0e-3
        );
    }

    #[test]
    fn lights_land_in_the_clusters_they_overlap() {
        let camera = Camera::look_at(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
        let extent = UVec2::new(1920, 1080);
        let inv_proj = camera.projection(extent).inverse();
        let view = camera.view();
        let depth = ClusterDepth::default();
        let lights = [
            PointLight::new(Vec3::ZERO, Vec3::ONE, 1.0, 0.5),
            PointLight::new(Vec3::new(0.0, 0.0, 20.0), Vec3::ONE, 1.0, 1.0),
        ];
        let masks = reference_masks(&inv_proj, &view, depth, &lights, 1, 0.0);
        let center_slice = depth.slice(10.0);
        let center = |x: u32, y: u32| (x + GRID[0] * (y + GRID[1] * center_slice)) as usize;
        assert_eq!(masks[center(7, 4)] & 1, 1);
        assert_eq!(masks[center(8, 4)] & 1, 1);
        assert_eq!(masks[center(0, 0)] & 1, 0);
        let far_slice = (x_y_far(depth, 30.0)) as usize;
        assert_eq!(masks[far_slice] & 1, 0);
        assert!(
            masks.iter().all(|mask| mask & 2 == 0),
            "a light behind the camera touches nothing"
        );
        let touched = masks.iter().filter(|mask| **mask & 1 == 1).count();
        assert!((4..40).contains(&touched), "{touched} clusters");
    }

    fn x_y_far(depth: ClusterDepth, distance: f32) -> u32 {
        7 + GRID[0] * (4 + GRID[1] * depth.slice(distance))
    }
}
