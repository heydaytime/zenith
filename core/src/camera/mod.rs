mod orbit;

pub use orbit::{OrbitController, OrbitPose};

use glam::{Mat4, Quat, UVec2, Vec2, Vec3, Vec4};

use crate::frame::FrameTime;
use crate::pick::Ray;

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const DEPTH_CLEAR: f32 = 0.0;
pub const DEPTH_COMPARE: wgpu::CompareFunction = wgpu::CompareFunction::Greater;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub position: Vec3,
    pub rotation: Quat,
    pub fov_y: f32,
    pub near: f32,
    pub jitter_px: Vec2,
    pub lens: Lens,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Lens {
    #[default]
    Centered,
    Shifted {
        aspect: f32,
        center: Vec2,
    },
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 0.0, 5.0),
            rotation: Quat::IDENTITY,
            fov_y: 50.0_f32.to_radians(),
            near: 0.05,
            jitter_px: Vec2::ZERO,
            lens: Lens::Centered,
        }
    }
}

impl Camera {
    pub fn look_at(position: Vec3, target: Vec3, up: Vec3) -> Self {
        let mut camera = Self {
            position,
            ..Self::default()
        };
        camera.aim(target, up);
        camera
    }

    pub fn aim(&mut self, target: Vec3, up: Vec3) {
        let view = glam::camera::rh::view::look_at_mat4(self.position, target, up);
        self.rotation = Quat::from_mat4(&view.inverse());
    }

    pub fn forward(&self) -> Vec3 {
        self.rotation * Vec3::NEG_Z
    }

    pub fn view(&self) -> Mat4 {
        Mat4::from_rotation_translation(self.rotation, self.position).inverse()
    }

    pub fn projection(&self, extent: UVec2) -> Mat4 {
        let (aspect, center) = match self.lens {
            Lens::Centered => (aspect(extent), Vec2::ZERO),
            Lens::Shifted { aspect, center } => (aspect, center),
        };
        let mut projection = glam::camera::rh::proj::directx::perspective_infinite_reverse(
            self.fov_y, aspect, self.near,
        );
        projection.z_axis.x -= center.x;
        projection.z_axis.y -= center.y;
        projection
    }

    pub fn jittered_projection(&self, extent: UVec2) -> Mat4 {
        let mut projection = self.projection(extent);
        let offset = jitter_ndc(self.jitter_px, extent);
        projection.z_axis.x -= offset.x;
        projection.z_axis.y -= offset.y;
        projection
    }

    pub fn ray(&self, pixel: Vec2, extent: UVec2) -> Ray {
        let size = extent.max(UVec2::ONE).as_vec2();
        let ndc = Vec2::new(pixel.x / size.x * 2.0 - 1.0, 1.0 - pixel.y / size.y * 2.0);
        let near = self.projection(extent).inverse() * Vec4::new(ndc.x, ndc.y, 1.0, 1.0);
        let view_direction = near.truncate() / near.w;
        Ray::new(self.position, self.rotation * view_direction)
    }
}

fn aspect(extent: UVec2) -> f32 {
    let size = extent.max(UVec2::ONE).as_vec2();
    size.x / size.y
}

fn jitter_ndc(jitter_px: Vec2, extent: UVec2) -> Vec2 {
    let size = extent.max(UVec2::ONE).as_vec2();
    Vec2::new(jitter_px.x * 2.0 / size.x, -jitter_px.y * 2.0 / size.y)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CameraUniform {
    pub view: [f32; 16],
    pub proj: [f32; 16],
    pub view_proj: [f32; 16],
    pub inv_view: [f32; 16],
    pub inv_proj: [f32; 16],
    pub inv_view_proj: [f32; 16],
    pub prev_view_proj: [f32; 16],
    pub unjittered_view_proj: [f32; 16],
    pub position: [f32; 4],
    pub viewport: [f32; 4],
    pub jitter: [f32; 4],
    pub time: [f32; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraHistory {
    previous: Option<(Mat4, Vec2)>,
}

impl CameraHistory {
    pub fn uniform(
        &mut self,
        camera: &Camera,
        extent: UVec2,
        time: FrameTime,
        render_scale: f32,
    ) -> CameraUniform {
        let view = camera.view();
        let proj = camera.jittered_projection(extent);
        let unjittered_view_proj = camera.projection(extent) * view;
        let view_proj = proj * view;
        let jitter = jitter_ndc(camera.jitter_px, extent);
        let (prev_view_proj, prev_jitter) = self.previous.unwrap_or((unjittered_view_proj, jitter));
        self.previous = Some((unjittered_view_proj, jitter));
        let size = extent.max(UVec2::ONE).as_vec2();
        CameraUniform {
            view: view.to_cols_array(),
            proj: proj.to_cols_array(),
            view_proj: view_proj.to_cols_array(),
            inv_view: view.inverse().to_cols_array(),
            inv_proj: proj.inverse().to_cols_array(),
            inv_view_proj: view_proj.inverse().to_cols_array(),
            prev_view_proj: prev_view_proj.to_cols_array(),
            unjittered_view_proj: unjittered_view_proj.to_cols_array(),
            position: camera.position.extend(camera.near).to_array(),
            viewport: [size.x, size.y, size.x.recip(), size.y.recip()],
            jitter: [jitter.x, jitter.y, prev_jitter.x, prev_jitter.y],
            time: [
                (time.seconds % 3600.0) as f32,
                time.dt,
                (time.index % (1 << 24)) as f32,
                render_scale,
            ],
        }
    }

    pub fn reset(&mut self) {
        self.previous = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraRig {
    pub camera: Camera,
    pub orbit: OrbitController,
    history: CameraHistory,
}

impl CameraRig {
    pub fn new(camera: Camera, orbit: OrbitController) -> Self {
        let mut rig = Self {
            camera,
            orbit,
            history: CameraHistory::default(),
        };
        rig.orbit.apply(&mut rig.camera);
        rig
    }

    pub fn update(&mut self, input: &crate::input::InputState, dt: f32) {
        self.orbit.update(input, dt);
        self.orbit.apply(&mut self.camera);
    }

    pub fn uniform(&mut self, extent: UVec2, time: FrameTime, render_scale: f32) -> CameraUniform {
        self.history
            .uniform(&self.camera, extent, time, render_scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_z_maps_near_to_one_and_far_toward_zero() {
        let camera = Camera::default();
        let extent = UVec2::new(1280, 720);
        let proj = camera.projection(extent);
        let near = proj * Vec4::new(0.0, 0.0, -camera.near, 1.0);
        assert!((near.z / near.w - 1.0).abs() < 1e-5);
        let far = proj * Vec4::new(0.0, 0.0, -1.0e7, 1.0);
        let depth = far.z / far.w;
        assert!(depth > 0.0 && depth < 1e-7);
    }

    #[test]
    fn center_ray_points_forward_and_corner_ray_diverges() {
        let camera = Camera::look_at(Vec3::new(0.0, 2.0, 10.0), Vec3::new(0.0, 2.0, 0.0), Vec3::Y);
        let extent = UVec2::new(800, 600);
        let center = camera.ray(Vec2::new(400.0, 300.0), extent);
        assert!(center.direction.distance(Vec3::NEG_Z) < 1e-4);
        let corner = camera.ray(Vec2::new(0.0, 0.0), extent);
        assert!(corner.direction.x < 0.0 && corner.direction.y > 0.0);
        let half_fov = (corner.direction.y / -corner.direction.z).atan();
        assert!((half_fov - camera.fov_y * 0.5).abs() < 1e-3);
    }

    #[test]
    fn history_carries_previous_view_projection() {
        let mut history = CameraHistory::default();
        let extent = UVec2::new(64, 64);
        let mut camera = Camera::default();
        let first = history.uniform(&camera, extent, FrameTime::default(), 1.0);
        assert_eq!(first.prev_view_proj, first.unjittered_view_proj);
        camera.position.x += 1.0;
        let second = history.uniform(&camera, extent, FrameTime::default(), 1.0);
        assert_eq!(second.prev_view_proj, first.unjittered_view_proj);
        assert_ne!(second.view_proj, first.view_proj);
    }

    #[test]
    fn shifted_lens_puts_the_optical_axis_at_its_center() {
        let extent = UVec2::new(300, 200);
        let center = Vec2::new(0.4, -0.25);
        let camera = Camera {
            lens: Lens::Shifted {
                aspect: 1.25,
                center,
            },
            ..Camera::default()
        };
        let axis = camera.projection(extent) * Vec4::new(0.0, 0.0, -3.0, 1.0);
        assert!((axis.truncate().truncate() / axis.w).distance(center) < 1e-6);
        let pixel = Vec2::new((center.x + 1.0) * 150.0, (1.0 - center.y) * 100.0);
        assert!(camera.ray(pixel, extent).direction.distance(Vec3::NEG_Z) < 1e-5);
        let edge =
            camera.projection(extent) * Vec4::new(0.0, (camera.fov_y * 0.5).tan(), -1.0, 1.0);
        assert!((edge.y / edge.w - center.y - 1.0).abs() < 1e-5);
        let side = camera.projection(extent)
            * Vec4::new(1.25 * (camera.fov_y * 0.5).tan(), 0.0, -1.0, 1.0);
        assert!((side.x / side.w - center.x - 1.0).abs() < 1e-5);
    }

    #[test]
    fn jitter_shifts_projected_points_by_pixels() {
        let extent = UVec2::new(100, 100);
        let camera = Camera {
            jitter_px: Vec2::new(0.5, 0.0),
            ..Camera::default()
        };
        let point = Vec4::new(0.3, 0.2, -4.0, 1.0);
        let plain = camera.projection(extent) * point;
        let jittered = camera.jittered_projection(extent) * point;
        let shift_px = (jittered.x / jittered.w - plain.x / plain.w) * 50.0;
        assert!((shift_px.abs() - 0.5).abs() < 1e-4);
    }
}
