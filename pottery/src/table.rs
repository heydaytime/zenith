use zenith_core::Gpu;
use zenith_core::glam::{Affine3A, Quat, Vec2, Vec3};
use zenith_core::mesh::{MeshData, cube, plane};
use zenith_core::wgpu;
use zenith_pbr::hdr::HdrImage;
use zenith_pbr::material::{MaterialDesc, MaterialTextures, TextureSource};
use zenith_pbr::{Instance, PbrError, PbrScene};

use crate::lathe::{Profile, lathe};

pub const SUN: Vec3 = Vec3::new(-0.78, 0.44, 0.44);
const WINDOW_AT: f32 = 16.0;
const PANE: Vec2 = Vec2::new(2.3, 3.3);
const WINDOW_RISE: f32 = 1.5;
const BAR: f32 = 0.16;
const BLIND: f32 = 14.0;

const CLAY: [f32; 3] = [0.42, 0.25, 0.16];
const CREAM: [f32; 3] = [0.80, 0.74, 0.63];
const CELADON: [f32; 3] = [0.36, 0.47, 0.40];
const INK: [f32; 3] = [0.035, 0.045, 0.060];
const OCHRE: [f32; 3] = [0.62, 0.36, 0.13];
const LEMON: [f32; 3] = [0.86, 0.60, 0.07];

struct Vessel {
    shape: &'static [(f32, f32)],
    at: (f32, f32),
    wall: f32,
    rings: f32,
    dip: f32,
    glaze: [f32; 3],
    roughness: f32,
}

const VESSELS: [Vessel; 5] = [
    Vessel {
        shape: &[
            (0.52, 0.0),
            (0.74, 0.35),
            (1.02, 1.05),
            (0.98, 1.75),
            (0.56, 2.45),
            (0.33, 2.95),
            (0.32, 3.45),
            (0.50, 3.86),
        ],
        at: (-1.35, -0.75),
        wall: 0.07,
        rings: 0.0025,
        dip: 0.42,
        glaze: CREAM,
        roughness: 0.32,
    },
    Vessel {
        shape: &[
            (0.36, 0.0),
            (0.52, 0.12),
            (1.05, 0.55),
            (1.36, 1.02),
            (1.46, 1.36),
        ],
        at: (1.75, 0.0),
        wall: 0.07,
        rings: 0.0035,
        dip: 0.30,
        glaze: CELADON,
        roughness: 0.22,
    },
    Vessel {
        shape: &[
            (0.46, 0.0),
            (0.60, 0.30),
            (0.68, 0.95),
            (0.62, 1.70),
            (0.40, 2.12),
            (0.30, 2.34),
            (0.36, 2.52),
        ],
        at: (0.35, -1.75),
        wall: 0.06,
        rings: 0.002,
        dip: 0.0,
        glaze: INK,
        roughness: 0.28,
    },
    Vessel {
        shape: &[(0.38, 0.0), (0.48, 0.08), (0.56, 0.45), (0.58, 0.95)],
        at: (-0.12, 0.95),
        wall: 0.05,
        rings: 0.003,
        dip: 0.34,
        glaze: OCHRE,
        roughness: 0.36,
    },
    Vessel {
        shape: &[(0.30, 0.0), (0.46, 0.10), (0.78, 0.30), (0.98, 0.46)],
        at: (-2.35, 1.05),
        wall: 0.05,
        rings: 0.002,
        dip: 0.0,
        glaze: CREAM,
        roughness: 0.42,
    },
];

const LEMON_SHAPE: [(f32, f32); 7] = [
    (0.0, -0.50),
    (0.09, -0.47),
    (0.27, -0.31),
    (0.36, 0.0),
    (0.27, 0.31),
    (0.09, 0.46),
    (0.0, 0.52),
];

const LEMONS: [(f32, f32, f32); 3] = [(0.95, 1.45, 0.5), (1.42, -0.12, 1.9), (2.00, 0.12, -0.7)];
const IN_THE_BOWL: f32 = 0.82;

fn points(shape: &[(f32, f32)]) -> Vec<Vec2> {
    shape.iter().map(|&point| Vec2::from(point)).collect()
}

fn matte(color: [f32; 3], roughness: f32, speckle: Option<&wgpu::TextureView>) -> MaterialDesc {
    MaterialDesc {
        base_color: [color[0], color[1], color[2], 1.0],
        metallic: 0.0,
        roughness,
        textures: MaterialTextures {
            base_color: speckle.cloned().map(TextureSource::View),
            ..MaterialTextures::default()
        },
        ..MaterialDesc::default()
    }
}

fn place(
    gpu: &Gpu,
    scene: &mut PbrScene,
    mesh: &MeshData,
    material: MaterialDesc,
    at: &[Affine3A],
) -> Result<(), PbrError> {
    let mesh = scene.add_mesh(gpu, mesh)?;
    let material = scene.add_material(gpu, material)?;
    let batch = scene.add_batch(mesh, material, at.len() as u32, true)?;
    for transform in at {
        scene.push_instance(batch, &Instance::new(*transform))?;
    }
    Ok(())
}

fn window() -> Vec<Affine3A> {
    let facing = Quat::from_rotation_arc(Vec3::Z, SUN.normalize());
    let bar = |centre: Vec2, half: Vec2| {
        Affine3A::from_scale_rotation_translation(
            Vec3::new(half.x, half.y, 0.05),
            facing,
            SUN.normalize() * WINDOW_AT + facing * (centre + Vec2::Y * WINDOW_RISE).extend(0.0),
        )
    };
    let opening = Vec2::new(PANE.x * 1.5, PANE.y);
    let mut bars = vec![
        bar(Vec2::X * (opening.x + BLIND), Vec2::splat(BLIND)),
        bar(Vec2::NEG_X * (opening.x + BLIND), Vec2::splat(BLIND)),
        bar(Vec2::Y * (opening.y + BLIND), Vec2::splat(BLIND)),
        bar(Vec2::NEG_Y * (opening.y + BLIND), Vec2::splat(BLIND)),
        bar(Vec2::ZERO, Vec2::new(opening.x, BAR * 0.5)),
    ];
    bars.extend([-0.5, 0.5].map(|side| {
        bar(
            Vec2::new(PANE.x * side, 0.0),
            Vec2::new(BAR * 0.5, opening.y),
        )
    }));
    bars
}

pub fn lay(gpu: &Gpu, scene: &mut PbrScene, speckle: &wgpu::TextureView) -> Result<(), PbrError> {
    let linen = matte([0.56, 0.47, 0.37], 0.85, None);
    let plaster = matte([0.58, 0.50, 0.41], 0.95, None);
    place(gpu, scene, &plane(60.0, 1), linen, &[Affine3A::IDENTITY])?;
    let upright = Affine3A::from_translation(Vec3::new(0.0, 0.0, -4.2))
        * Affine3A::from_rotation_x(std::f32::consts::FRAC_PI_2);
    place(gpu, scene, &plane(60.0, 1), plaster, &[upright])?;
    place(
        gpu,
        scene,
        &cube(1.0),
        matte([0.5; 3], 1.0, None),
        &window(),
    )?;
    for vessel in &VESSELS {
        let at = [Affine3A::from_translation(Vec3::new(
            vessel.at.0,
            0.0,
            vessel.at.1,
        ))];
        let profile = Profile::vessel(&points(vessel.shape), vessel.wall, vessel.rings);
        let (foot, glazed) = profile.dipped(vessel.dip);
        place(gpu, scene, &lathe(&foot), matte(CLAY, 0.8, None), &at)?;
        let glaze = matte(vessel.glaze, vessel.roughness, Some(speckle));
        place(gpu, scene, &lathe(&glazed), glaze, &at)?;
    }
    let lemons = LEMONS.map(|(x, z, turn)| {
        let inside = Vec2::new(x, z).distance(Vec2::from(VESSELS[1].at)) < 0.5;
        let height = if inside { IN_THE_BOWL } else { 0.36 };
        Affine3A::from_translation(Vec3::new(x, height, z))
            * Affine3A::from_rotation_y(turn)
            * Affine3A::from_rotation_z(1.45)
    });
    let peel = Profile::solid(&points(&LEMON_SHAPE)).outside;
    place(gpu, scene, &lathe(&peel), matte(LEMON, 0.42, None), &lemons)
}

fn within(value: f32, half: f32) -> f32 {
    ((half - value.abs()) * 24.0).clamp(0.0, 1.0)
}

pub fn room() -> HdrImage {
    let toward = SUN.normalize();
    let right = toward.cross(Vec3::Y).normalize();
    let up = right.cross(toward);
    HdrImage::paint(1024, 512, |direction| {
        let walls = Vec3::new(0.17, 0.135, 0.105) * (0.55 + 0.45 * direction.y.max(-0.6));
        let facing = direction.dot(toward);
        if facing <= 0.0 {
            return walls;
        }
        let at = Vec2::new(direction.dot(right), direction.dot(up)) / facing;
        let pane = |x: f32| {
            within(at.x - x, 0.17) * (within(at.y - 0.25, 0.22) + within(at.y + 0.25, 0.22))
        };
        let glass = pane(-0.4) + pane(0.0) + pane(0.4);
        walls + Vec3::new(5.6, 6.6, 7.9) * glass
    })
}
