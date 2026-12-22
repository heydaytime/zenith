use zenith_core::glam::Vec3;

use crate::config::LabPost;

pub const COLUMNS: usize = 7;
pub const ROWS: usize = 5;
pub const GRID_SPHERES: usize = COLUMNS * ROWS;
pub const LIGHTS: usize = 4;
pub const INSTANCES: usize = GRID_SPHERES + LIGHTS;

const SPACING: f32 = 1.25;
const RADIUS: f32 = 0.42;
const EMISSIVE_ROW: usize = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SphereInstance {
    pub center: [f32; 3],
    pub radius: f32,
    pub albedo: [f32; 3],
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub metallic: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LightRecord {
    pub position: [f32; 3],
    pub radius: f32,
    pub color: [f32; 3],
    pub pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LightsUniform {
    pub items: [LightRecord; LIGHTS],
    pub sky: [f32; 4],
    pub horizon: [f32; 4],
    pub moon_direction: [f32; 4],
    pub moon_color: [f32; 4],
    pub counts: [u32; 4],
    pub grid: [f32; 4],
    pub occluders: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct OrbitingLight {
    color: Vec3,
    power: f32,
    orbit_radius: f32,
    height: f32,
    speed: f32,
    phase: f32,
}

const ORBITS: [OrbitingLight; LIGHTS] = [
    OrbitingLight {
        color: Vec3::new(1.0, 0.62, 0.32),
        power: 14.0,
        orbit_radius: 4.6,
        height: 1.7,
        speed: 0.35,
        phase: 0.0,
    },
    OrbitingLight {
        color: Vec3::new(0.35, 0.6, 1.0),
        power: 12.0,
        orbit_radius: 3.4,
        height: 1.2,
        speed: -0.5,
        phase: 1.7,
    },
    OrbitingLight {
        color: Vec3::new(1.0, 0.3, 0.55),
        power: 9.0,
        orbit_radius: 5.4,
        height: 2.2,
        speed: 0.22,
        phase: 3.6,
    },
    OrbitingLight {
        color: Vec3::new(0.5, 1.0, 0.65),
        power: 7.0,
        orbit_radius: 2.4,
        height: 1.0,
        speed: 0.8,
        phase: 5.0,
    },
];

const HUES: [Vec3; COLUMNS] = [
    Vec3::new(0.85, 0.18, 0.12),
    Vec3::new(0.95, 0.55, 0.12),
    Vec3::new(0.9, 0.85, 0.25),
    Vec3::new(0.25, 0.75, 0.3),
    Vec3::new(0.15, 0.55, 0.9),
    Vec3::new(0.45, 0.3, 0.9),
    Vec3::new(0.9, 0.3, 0.7),
];

const EMISSIVE_STRENGTH: [f32; COLUMNS] = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];

fn saturate(color: Vec3) -> Vec3 {
    let floor = color.min_element();
    (color - Vec3::splat(floor * 0.85)) / color.max_element()
}

fn grid_x(column: usize) -> f32 {
    (column as f32 - (COLUMNS as f32 - 1.0) * 0.5) * SPACING
}

fn grid_z(row: usize) -> f32 {
    (row as f32 - (ROWS as f32 - 1.0) * 0.5) * SPACING
}

fn grid_sphere(row: usize, column: usize) -> SphereInstance {
    let x = grid_x(column);
    let z = grid_z(row);
    let roughness = 0.06 + 0.9 * column as f32 / (COLUMNS as f32 - 1.0);
    let hue = HUES[column];
    let (albedo, metallic, emissive) = match row {
        0 => (hue, 0.0, Vec3::ZERO),
        1 => (Vec3::new(1.0, 0.76, 0.33), 1.0, Vec3::ZERO),
        EMISSIVE_ROW => (hue * 0.2, 0.0, saturate(hue) * EMISSIVE_STRENGTH[column]),
        3 => (Vec3::splat(0.8), 0.0, Vec3::ZERO),
        _ => (Vec3::new(0.95, 0.64, 0.54), 1.0, Vec3::ZERO),
    };
    SphereInstance {
        center: [x, RADIUS, z],
        radius: RADIUS,
        albedo: albedo.to_array(),
        roughness: if row == EMISSIVE_ROW { 0.4 } else { roughness },
        emissive: emissive.to_array(),
        metallic,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LabWorld {
    pub spheres: [SphereInstance; INSTANCES],
    pub previous: [[f32; 4]; INSTANCES],
    pub lights: LightsUniform,
    pub post: LabPost,
}

impl Default for LabWorld {
    fn default() -> Self {
        let mut spheres = [SphereInstance::default(); INSTANCES];
        for (index, sphere) in spheres.iter_mut().take(GRID_SPHERES).enumerate() {
            *sphere = grid_sphere(index / COLUMNS, index % COLUMNS);
        }
        let moon = Vec3::new(-0.45, 0.62, -0.64).normalize();
        let mut world = Self {
            spheres,
            previous: [[0.0; 4]; INSTANCES],
            post: LabPost::default(),
            lights: LightsUniform {
                items: [LightRecord::default(); LIGHTS],
                sky: [0.05, 0.075, 0.13, 0.0],
                horizon: [0.035, 0.032, 0.04, 0.0],
                moon_direction: moon.extend(0.0).to_array(),
                moon_color: [0.16, 0.2, 0.3, 0.0],
                counts: [
                    GRID_SPHERES as u32,
                    LIGHTS as u32,
                    COLUMNS as u32,
                    ROWS as u32,
                ],
                grid: [grid_x(0), grid_z(0), SPACING, 0.0],
                occluders: [0.0, 2.0 * RADIUS, RADIUS, 0.0],
            },
        };
        world.animate(0.0);
        world.remember();
        world
    }
}

impl LabWorld {
    fn remember(&mut self) {
        for (previous, sphere) in self.previous.iter_mut().zip(&self.spheres) {
            *previous = [sphere.center[0], sphere.center[1], sphere.center[2], 0.0];
        }
    }

    pub fn animate(&mut self, seconds: f64) {
        self.remember();
        let time = seconds as f32;
        for (index, orbit) in ORBITS.iter().enumerate() {
            let angle = orbit.phase + time * orbit.speed;
            let bob = (time * 0.9 + orbit.phase).sin() * 0.25;
            let position = Vec3::new(
                angle.cos() * orbit.orbit_radius,
                orbit.height + bob,
                angle.sin() * orbit.orbit_radius * 0.7,
            );
            let radiance = orbit.color * orbit.power;
            self.lights.items[index] = LightRecord {
                position: position.to_array(),
                radius: 0.12,
                color: radiance.to_array(),
                pad: 0.0,
            };
            self.spheres[GRID_SPHERES + index] = SphereInstance {
                center: position.to_array(),
                radius: 0.07,
                albedo: [0.0; 3],
                roughness: 1.0,
                emissive: (orbit.color * 40.0).to_array(),
                metallic: 0.0,
            };
        }
    }
}
