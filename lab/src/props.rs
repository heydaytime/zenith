use zenith_core::glam::Vec3;

use crate::world::SphereInstance;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Prop {
    pub center: [f32; 3],
    pub yaw: f32,
    pub half_extent: [f32; 3],
    pub pad: f32,
    pub albedo: [f32; 3],
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub metallic: f32,
}

const STONE: [f32; 3] = [0.5, 0.48, 0.45];
const STEEL: [f32; 3] = [0.95, 0.93, 0.88];
const RODS: usize = 24;
const BULBS: usize = 20;

fn block(center: Vec3, half_extent: Vec3, yaw: f32, albedo: [f32; 3], roughness: f32) -> Prop {
    Prop {
        center: center.to_array(),
        yaw,
        half_extent: half_extent.to_array(),
        pad: 0.0,
        albedo,
        roughness,
        emissive: [0.0; 3],
        metallic: 0.0,
    }
}

fn metal(center: Vec3, half_extent: Vec3, yaw: f32) -> Prop {
    Prop {
        metallic: 1.0,
        ..block(center, half_extent, yaw, STEEL, 0.12)
    }
}

pub fn props() -> Vec<Prop> {
    let mut props = vec![
        block(
            Vec3::new(0.0, 0.4, -3.3),
            Vec3::new(4.6, 0.4, 0.15),
            0.0,
            STONE,
            0.7,
        ),
        block(
            Vec3::new(4.75, 0.15, 0.4),
            Vec3::new(0.6, 0.15, 0.9),
            0.0,
            STONE,
            0.6,
        ),
        block(
            Vec3::new(4.9, 0.45, 0.55),
            Vec3::new(0.45, 0.15, 0.75),
            0.0,
            STONE,
            0.6,
        ),
        block(
            Vec3::new(5.05, 0.75, 0.7),
            Vec3::new(0.3, 0.15, 0.6),
            0.0,
            STONE,
            0.6,
        ),
        block(
            Vec3::new(-4.7, 0.9, -1.2),
            Vec3::new(0.3, 0.9, 0.3),
            0.3,
            STONE,
            0.5,
        ),
        metal(
            Vec3::new(-3.0, 1.05, 1.6),
            Vec3::new(0.006, 0.006, 3.2),
            0.65,
        ),
        metal(
            Vec3::new(-2.6, 1.35, 1.9),
            Vec3::new(0.004, 0.004, 3.0),
            0.55,
        ),
        Prop {
            emissive: [42.0, 39.0, 34.0],
            ..block(
                Vec3::new(0.0, 2.2, 15.0),
                Vec3::new(6.0, 2.2, 0.1),
                0.0,
                STONE,
                0.9,
            )
        },
    ];
    for height in [1.15, 1.45, 1.75] {
        props.push(metal(
            Vec3::new(0.0, height, -3.27),
            Vec3::new(4.5, 0.004, 0.004),
            0.0,
        ));
    }
    for index in 0..RODS {
        let x = -4.4 + index as f32 * 0.38;
        let width = 0.007 + 0.004 * (index % 3) as f32;
        props.push(metal(
            Vec3::new(x, 1.5, -3.3),
            Vec3::new(width, 0.7, width),
            0.0,
        ));
    }
    props
}

const BULB_COLORS: [[f32; 3]; 4] = [
    [1.0, 0.78, 0.45],
    [1.0, 0.55, 0.3],
    [0.55, 0.75, 1.0],
    [1.0, 0.92, 0.75],
];

pub fn bulbs() -> Vec<SphereInstance> {
    let start = Vec3::new(1.9, 1.95, 4.5);
    let end = Vec3::new(-9.0, 2.4, -20.0);
    (0..BULBS)
        .map(|index| {
            let t = (index as f32 / (BULBS - 1) as f32).powf(1.6);
            let sag = (t * std::f32::consts::PI).sin() * 0.7;
            let center = start.lerp(end, t) - Vec3::Y * sag;
            let color = Vec3::from(BULB_COLORS[index % BULB_COLORS.len()]);
            SphereInstance {
                center: center.to_array(),
                radius: 0.025 + 0.02 * t,
                albedo: [0.0; 3],
                roughness: 1.0,
                emissive: (color * 60.0).to_array(),
                metallic: 0.0,
            }
        })
        .collect()
}
