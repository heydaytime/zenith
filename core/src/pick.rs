use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

impl Ray {
    pub fn new(origin: Vec3, direction: Vec3) -> Self {
        Self {
            origin,
            direction: direction.normalize(),
        }
    }

    pub fn at(&self, distance: f32) -> Vec3 {
        self.origin + self.direction * distance
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub const EMPTY: Self = Self {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };

    pub fn from_points(points: impl IntoIterator<Item = Vec3>) -> Self {
        points.into_iter().fold(Self::EMPTY, |bounds, point| Self {
            min: bounds.min.min(point),
            max: bounds.max.max(point),
        })
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn half_extent(&self) -> Vec3 {
        (self.max - self.min) * 0.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    pub center: Vec3,
    pub radius: f32,
}

pub fn ray_sphere(ray: &Ray, sphere: &Sphere) -> Option<f32> {
    let offset = ray.origin - sphere.center;
    let b = offset.dot(ray.direction);
    let c = offset.length_squared() - sphere.radius * sphere.radius;
    let discriminant = b * b - c;
    if discriminant < 0.0 {
        return None;
    }
    let root = discriminant.sqrt();
    let near = -b - root;
    let far = -b + root;
    if near >= 0.0 {
        Some(near)
    } else if far >= 0.0 {
        Some(far)
    } else {
        None
    }
}

pub fn ray_aabb(ray: &Ray, bounds: &Aabb) -> Option<f32> {
    let inverse = ray.direction.recip();
    let t0 = (bounds.min - ray.origin) * inverse;
    let t1 = (bounds.max - ray.origin) * inverse;
    let enter = t0.min(t1).max_element();
    let exit = t0.max(t1).min_element();
    if exit < enter.max(0.0) {
        None
    } else {
        Some(enter.max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sphere_hit_from_outside_and_inside() {
        let sphere = Sphere {
            center: Vec3::new(0.0, 0.0, -5.0),
            radius: 1.0,
        };
        let outside = Ray::new(Vec3::ZERO, Vec3::NEG_Z);
        assert_eq!(ray_sphere(&outside, &sphere), Some(4.0));
        let inside = Ray::new(sphere.center, Vec3::X);
        assert_eq!(ray_sphere(&inside, &sphere), Some(1.0));
        let miss = Ray::new(Vec3::ZERO, Vec3::Z);
        assert_eq!(ray_sphere(&miss, &sphere), None);
    }

    #[test]
    fn box_hit_and_miss() {
        let bounds = Aabb {
            min: Vec3::splat(-1.0),
            max: Vec3::splat(1.0),
        };
        let hit = Ray::new(Vec3::new(-5.0, 0.0, 0.0), Vec3::X);
        assert_eq!(ray_aabb(&hit, &bounds), Some(4.0));
        let miss = Ray::new(Vec3::new(-5.0, 3.0, 0.0), Vec3::X);
        assert_eq!(ray_aabb(&miss, &bounds), None);
        let behind = Ray::new(Vec3::new(5.0, 0.0, 0.0), Vec3::X);
        assert_eq!(ray_aabb(&behind, &bounds), None);
    }
}
