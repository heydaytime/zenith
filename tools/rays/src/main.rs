use std::path::PathBuf;

use zenith_core::camera::Camera;
use zenith_core::glam::{Affine3A, Quat, UVec2, Vec3};
use zenith_core::mesh::{MeshData, TorusKnot, cube, plane, torus_knot, uv_sphere};
use zenith_headless::HeadlessError;
use zenith_pbr::material::{Glass, MaterialDesc};
use zenith_pbr::{
    Influence, Instance, JointsId, Lamp, LampShape, MeshId, MorphTarget, PbrConfig, PbrScene, Sun,
};
use zenith_rays::{Stage, Studio, StudioError};

const SIZE: UVec2 = UVec2::new(1920, 1080);

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error(transparent)]
    Studio(#[from] StudioError),
    #[error(transparent)]
    Headless(#[from] HeadlessError),
    #[error(transparent)]
    Pbr(#[from] zenith_pbr::PbrError),
}

fn paint(color: [f32; 3], metallic: f32, roughness: f32) -> MaterialDesc {
    let [r, g, b] = color;
    MaterialDesc {
        base_color: [r, g, b, 1.0],
        metallic,
        roughness,
        ..MaterialDesc::default()
    }
}

fn place(
    studio: &Studio,
    scene: &mut PbrScene,
    mesh: &MeshData,
    look: MaterialDesc,
    places: &[Affine3A],
) -> Result<(), Failure> {
    let mesh = scene.add_mesh(studio.gpu(), mesh)?;
    let look = scene.add_material(studio.gpu(), look)?;
    let batch = scene.add_batch(mesh, look, places.len() as u32, true)?;
    for at in places {
        scene.push_instance(batch, &Instance::new(*at))?;
    }
    Ok(())
}

fn gallery(studio: &Studio, trace: bool, glazed: bool) -> Result<Stage, Failure> {
    let mut scene = studio.scene(trace, |way| {
        Vec3::new(0.05, 0.07, 0.11) * (0.5 + 0.5 * way.y.max(0.0))
    });
    let at = |x, y, z| Affine3A::from_translation(Vec3::new(x, y, z));
    let slab = |size: Vec3, center: Vec3| {
        Affine3A::from_scale_rotation_translation(size * 0.5, Quat::IDENTITY, center)
    };
    let ball = uv_sphere(1.0, 96, 48);
    let block = cube(1.0);
    let floor = paint([0.33, 0.31, 0.3], 0.0, 0.18);
    place(
        studio,
        &mut scene,
        &plane(60.0, 1),
        floor,
        &[Affine3A::IDENTITY],
    )?;
    let wall = slab(Vec3::new(14.0, 6.0, 0.2), Vec3::new(0.0, 3.0, -4.0));
    place(
        studio,
        &mut scene,
        &block,
        paint([0.72, 0.7, 0.66], 0.0, 0.9),
        &[wall],
    )?;
    let side = slab(Vec3::new(0.2, 6.0, 9.0), Vec3::new(-5.2, 3.0, 0.0));
    place(
        studio,
        &mut scene,
        &block,
        paint([0.7, 0.09, 0.05], 0.0, 0.8),
        &[side],
    )?;
    let knot = torus_knot(&TorusKnot {
        radius: 0.72,
        tube: 0.2,
        ..TorusKnot::default()
    });
    place(
        studio,
        &mut scene,
        &knot,
        paint([1.0, 0.71, 0.29], 1.0, 0.22),
        &[at(0.0, 1.55, -0.6)],
    )?;
    let lacquer = MaterialDesc {
        coat: 1.0,
        coat_roughness: 0.04,
        ..paint([0.02, 0.1, 0.42], 0.0, 0.55)
    };
    place(studio, &mut scene, &ball, lacquer, &[at(-2.5, 1.0, 0.3)])?;
    place(
        studio,
        &mut scene,
        &ball,
        paint([0.95, 0.96, 0.97], 1.0, 0.03),
        &[at(2.5, 1.0, 0.1)],
    )?;
    let plinth = slab(Vec3::new(1.7, 0.4, 1.7), Vec3::new(0.0, 0.2, -0.6));
    place(
        studio,
        &mut scene,
        &block,
        paint([0.8, 0.8, 0.78], 0.0, 0.7),
        &[plinth],
    )?;
    let beads: Vec<Affine3A> = (0_u16..240)
        .map(|index| {
            let turn = f32::from(index) * 2.399_963;
            let out = 1.5 + 2.9 * (f32::from(index) / 240.0).sqrt();
            let size = 0.06 + 0.05 * (f32::from(index) * 0.618).fract();
            Affine3A::from_scale_rotation_translation(
                Vec3::splat(size),
                Quat::IDENTITY,
                Vec3::new(out * turn.cos(), size, 0.9 + 0.75 * out * turn.sin()),
            )
        })
        .filter(|bead| bead.translation.z > -3.5 && bead.translation.x > -4.8)
        .collect();
    let small = uv_sphere(1.0, 32, 16);
    place(
        studio,
        &mut scene,
        &small,
        paint([0.9, 0.55, 0.12], 0.0, 0.3),
        &beads,
    )?;
    let glow = MaterialDesc {
        emissive: [0.1, 0.75, 1.0],
        emissive_strength: 7.0,
        ..paint([0.0; 3], 0.0, 1.0)
    };
    let tube = slab(Vec3::new(0.09, 2.6, 0.09), Vec3::new(4.4, 1.3, -2.6));
    place(studio, &mut scene, &block, glow, &[tube])?;
    if glazed {
        let clear = MaterialDesc {
            glass: Some(Glass::default()),
            ..paint([1.0; 3], 0.0, 0.03)
        };
        place(
            studio,
            &mut scene,
            &uv_sphere(1.0, 192, 96),
            clear,
            &[Affine3A::from_scale_rotation_translation(
                Vec3::splat(0.62),
                Quat::IDENTITY,
                Vec3::new(-0.75, 0.62, 2.9),
            )],
        )?;
        let green = MaterialDesc {
            glass: Some(Glass {
                depth_color: [0.15, 0.75, 0.45],
                color_depth: 0.8,
                ..Glass::default()
            }),
            ..paint([1.0; 3], 0.0, 0.03)
        };
        place(
            studio,
            &mut scene,
            &block,
            green,
            &[Affine3A::from_scale_rotation_translation(
                Vec3::new(0.34, 0.6, 0.34),
                Quat::from_rotation_y(0.6),
                Vec3::new(0.85, 0.601, 2.5),
            )],
        )?;
        let frosted = MaterialDesc {
            glass: Some(Glass {
                thickness: 0.0,
                ..Glass::default()
            }),
            ..paint([0.95, 0.97, 1.0], 0.0, 0.35)
        };
        let pane = slab(Vec3::new(1.5, 2.2, 0.02), Vec3::new(3.3, 1.1, 1.9));
        place(studio, &mut scene, &block, frosted, &[pane])?;
    }
    scene.sun = Sun {
        illuminance: 0.0,
        ..Sun::default()
    };
    let panel = LampShape::Rect {
        width: 2.6,
        height: 1.4,
    };
    let overhead = Vec3::new(1.6, 4.6, 2.2);
    scene.lamps = vec![
        Lamp::new(
            panel,
            overhead,
            Vec3::new(0.0, 0.8, 0.0) - overhead,
            Vec3::splat(9.0),
        ),
        Lamp::new(
            LampShape::Disc { radius: 0.5 },
            Vec3::new(-4.3, 2.6, 2.6),
            Vec3::new(3.6, -1.6, -2.6),
            Vec3::new(20.0, 10.0, 4.0),
        ),
        Lamp::new(
            LampShape::Spot {
                radius: 0.05,
                inner: 0.2,
                outer: 0.3,
            },
            Vec3::new(0.0, 5.5, 1.5),
            Vec3::new(0.0, -4.0, -2.1),
            Vec3::new(50.0, 46.0, 40.0),
        ),
    ];
    let camera = Camera {
        fov_y: 38.0_f32.to_radians(),
        ..Camera::look_at(Vec3::new(1.2, 2.3, 8.2), Vec3::new(0.0, 1.15, 0.0), Vec3::Y)
    };
    Ok(studio.stage(scene, camera))
}

fn crowd(studio: &Studio) -> Result<(Stage, JointsId), Failure> {
    const PARTS: u32 = 600;
    let part = uv_sphere(0.2, 48, 24);
    let mut scene = PbrScene::new(
        studio.gpu(),
        PbrConfig {
            trace: true,
            max_instances: 1024,
            max_batches: 1024,
            max_materials: 4096,
            max_skinned_vertices: PARTS * part.vertices.len() as u32,
            max_joints: 1,
            environment_size: 128,
            vertex_capacity: 1 << 21,
            index_capacity: 1 << 23,
            ..PbrConfig::default()
        },
    );
    let look = scene.add_material(studio.gpu(), paint([0.5; 3], 0.0, 0.8))?;
    let joints = scene.add_joints(1)?;
    let whole = Influence {
        joints: [0; 4],
        weights: [1.0, 0.0, 0.0, 0.0],
    };
    for index in 0..PARTS {
        let mut moved = part.clone();
        for vertex in &mut moved.vertices {
            vertex.position[0] += 0.5 * ((index % 30) as f32 - 15.0);
            vertex.position[2] -= 0.5 * (index / 30) as f32;
        }
        let rest = scene.add_mesh(studio.gpu(), &moved)?;
        let influences = vec![whole; moved.vertices.len()];
        let skin = scene.add_skin(studio.gpu(), rest, &moved, &influences)?;
        let mesh = scene.add_skinned_mesh(studio.gpu(), skin, joints)?;
        let batch = scene.add_batch(mesh, look, 1, true)?;
        scene.push_instance(batch, &Instance::new(Affine3A::IDENTITY))?;
    }
    let camera = Camera::look_at(Vec3::new(0.0, 3.0, 6.0), Vec3::new(0.0, 0.0, -3.0), Vec3::Y);
    Ok((studio.stage(scene, camera), joints))
}

fn shapes(studio: &Studio, ball: &MeshData, targets: u16) -> Result<(Stage, MeshId), Failure> {
    let mut scene = studio.scene(true, |_| Vec3::splat(0.5));
    let look = scene.add_material(studio.gpu(), paint([0.5; 3], 0.0, 0.8))?;
    let rest = scene.add_mesh(studio.gpu(), ball)?;
    let shapes: Vec<MorphTarget> = (0..targets)
        .map(|target| {
            let turn = f32::from(target);
            let positions = ball.vertices.iter().map(|vertex| {
                let lift = 0.1 * (vertex.position[1] * 9.0 + turn).sin();
                vertex.normal.map(|part| part * lift)
            });
            MorphTarget {
                positions: positions.collect(),
                normals: Vec::new(),
            }
        })
        .collect();
    let morph = scene.add_morph(studio.gpu(), rest, ball, &shapes)?;
    let mesh = scene.add_morphed_mesh(studio.gpu(), morph)?;
    let batch = scene.add_batch(mesh, look, 1, true)?;
    scene.push_instance(batch, &Instance::new(Affine3A::IDENTITY))?;
    let camera = Camera::look_at(Vec3::new(0.0, 1.0, 4.0), Vec3::ZERO, Vec3::Y);
    Ok((studio.stage(scene, camera), mesh))
}

#[expect(clippy::print_stdout, reason = "the timings are this tool's output")]
fn main() -> Result<(), Failure> {
    let out = std::env::args_os()
        .nth(1)
        .map_or_else(|| PathBuf::from("rays"), PathBuf::from);
    let mut studio = Studio::open()?;
    println!("{}", studio.gpu().description());
    let (mut stage, joints) = crowd(&studio)?;
    for moving in [false, true] {
        let pose = move |scene: &mut PbrScene, sample: u32| {
            let rise = Affine3A::from_translation(Vec3::Y * 0.01 * sample as f32);
            if moving {
                scene.set_joints(joints, &[rise])?;
            }
            Ok(())
        };
        let picture = studio.film(&mut stage, SIZE, 32, pose)?;
        let each = picture.took.as_secs_f64() * 1000.0 / 32.0;
        println!("600 skinned parts, moving {moving}: {each:.2} ms each");
    }
    for (ball, targets) in [
        (uv_sphere(1.0, 512, 256), 2_u16),
        (uv_sphere(1.0, 128, 64), 298),
    ] {
        let (mut stage, mesh) = shapes(&studio, &ball, targets)?;
        let gpu = studio.gpu().clone();
        for moving in [false, true] {
            let pose = |scene: &mut PbrScene, sample: u32| {
                if moving {
                    let weight = 0.01 * (sample % 8) as f32;
                    scene.set_morph(&gpu, mesh, &vec![weight; usize::from(targets)])?;
                }
                Ok(())
            };
            let picture = studio.film(&mut stage, SIZE, 32, pose)?;
            let each = picture.took.as_secs_f64() * 1000.0 / 32.0;
            let vertices = ball.vertices.len();
            println!("{targets} shapes of {vertices} vertices, moving {moving}: {each:.2} ms each");
        }
    }
    for (name, trace, bounce, glazed) in [
        ("plain", false, false, false),
        ("shadows", true, false, false),
        ("traced", true, true, false),
        ("glass", true, true, true),
        ("glass-plain", false, false, true),
    ] {
        let mut stage = gallery(&studio, trace, glazed)?;
        stage.world.scene.tracing.bounce = bounce;
        for samples in [16, 64] {
            let picture = studio.shoot(&mut stage, SIZE, samples)?;
            let each = picture.took.as_secs_f64() * 1000.0 / f64::from(samples);
            println!("{name}, {samples} samples: {each:.2} ms each");
            let file = out.join(format!("{name}-{samples}.png"));
            picture.developed().save_png(&file)?;
        }
    }
    Ok(())
}
