use std::f32::consts::PI;

use zenith_core::camera::Camera;
use zenith_core::glam::{Affine3A, Quat, UVec2, Vec3};
use zenith_core::mesh::{MeshData, cube, plane, uv_sphere};
use zenith_pbr::material::MaterialDesc;
use zenith_pbr::{Instance, Lamp, LampShape, PbrError, PbrScene};
use zenith_rays::{Stage, Studio};

const SIZE: UVec2 = UVec2::new(32, 32);

fn dark(_: Vec3) -> Vec3 {
    Vec3::ZERO
}

fn surface(color: f32, metallic: f32, roughness: f32) -> MaterialDesc {
    MaterialDesc {
        base_color: [color, color, color, 1.0],
        metallic,
        roughness,
        ..MaterialDesc::default()
    }
}

fn put(
    studio: &Studio,
    scene: &mut PbrScene,
    mesh: &MeshData,
    look: MaterialDesc,
    at: Affine3A,
) -> Result<(), PbrError> {
    let mesh = scene.add_mesh(studio.gpu(), mesh)?;
    let material = scene.add_material(studio.gpu(), look)?;
    let batch = scene.add_batch(mesh, material, 1, true)?;
    scene.push_instance(batch, &Instance::new(at))?;
    Ok(())
}

fn bare(studio: &Studio, trace: bool, sky: impl Fn(Vec3) -> Vec3) -> PbrScene {
    let mut scene = studio.scene(trace, sky);
    scene.sun.illuminance = 0.0;
    scene
}

fn close_up(from: Vec3, at: Vec3) -> Camera {
    let up = if (at - from).normalize().y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    Camera {
        fov_y: 0.3_f32.to_radians(),
        ..Camera::look_at(from, at, up)
    }
}

fn floor_under(
    studio: &Studio,
    trace: bool,
    look: MaterialDesc,
    lamp: Lamp,
    eye: Vec3,
) -> Result<Stage, PbrError> {
    let mut scene = bare(studio, trace, dark);
    put(
        studio,
        &mut scene,
        &plane(40.0, 1),
        look,
        Affine3A::IDENTITY,
    )?;
    scene.lamps.push(lamp);
    Ok(studio.stage(scene, close_up(eye, Vec3::ZERO)))
}

fn lobe(n_dot_v: f32, l: Vec3, v: Vec3, alpha: f32) -> f32 {
    let n_dot_l = l.y;
    if n_dot_l <= 0.0 {
        return 0.0;
    }
    let a2 = alpha * alpha;
    let h = (l + v).normalize();
    let f = h.y * h.y * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * f * f);
    let smith = |a: f32, b: f32| a * (b * b * (1.0 - a2) + a2).sqrt();
    d * 0.5 / (smith(n_dot_l, n_dot_v) + smith(n_dot_v, n_dot_l)) * n_dot_l
}

fn albedo(v: Vec3, alpha: f32) -> f32 {
    let steps = 1024;
    let mut sum = 0.0;
    for i in 0..steps {
        let u = (i as f32 + 0.5) / steps as f32;
        let cos = ((1.0 - u) / (1.0 + (alpha * alpha - 1.0) * u)).sqrt();
        let sin = (1.0 - cos * cos).max(0.0).sqrt();
        for j in 0..steps {
            let (s, c) = ((j as f32 + 0.5) / steps as f32 * 2.0 * PI).sin_cos();
            let h = Vec3::new(sin * c, cos, sin * s);
            let l = 2.0 * v.dot(h) * h - v;
            if l.y > 0.0 {
                let a2 = alpha * alpha;
                let f = cos * cos * (a2 - 1.0) + 1.0;
                let chance = a2 / (PI * f * f) * cos / (4.0 * v.dot(h)).max(1e-6);
                sum += lobe(v.y, l, v, alpha) / chance;
            }
        }
    }
    sum / (steps * steps) as f32
}

fn reference(lamp: &Lamp, v: Vec3, diffuse: f32, f0: f32, roughness: f32) -> f32 {
    let alpha = roughness * roughness;
    let LampShape::Rect { width, height } = lamp.shape else {
        panic!("only rectangles are integrated");
    };
    let steps = 1500;
    let (across, up) = (lamp.rotation * Vec3::X, lamp.rotation * Vec3::Y);
    let facing = lamp.rotation * Vec3::NEG_Z;
    let area = width * height / (steps * steps) as f32;
    let mut sum = 0.0;
    for i in 0..steps {
        let x = ((i as f32 + 0.5) / steps as f32 - 0.5) * width;
        for j in 0..steps {
            let y = ((j as f32 + 0.5) / steps as f32 - 0.5) * height;
            let way = lamp.position + across * x + up * y;
            let l = way.normalize();
            let solid = (-l.dot(facing)).max(0.0) * area / way.length_squared();
            sum += solid * (diffuse / PI * l.y.max(0.0) + f0 * lobe(v.y, l, v, alpha));
        }
    }
    sum * lamp.light.x
}

fn near(what: &str, got: f32, want: f32, share: f32) {
    println!(
        "{what}: {got:.5} against {want:.5} ({:+.2}%)",
        (got / want - 1.0) * 100.0
    );
    assert!(
        (got / want - 1.0).abs() < share,
        "{what}: {got} should be {want}"
    );
}

#[test]
fn a_disc_lights_a_matte_floor_as_the_closed_form_says() {
    let mut studio = Studio::open().unwrap();
    for trace in [false, true] {
        let (radius, height) = (0.8, 1.5);
        let lamp = Lamp::new(
            LampShape::Disc { radius },
            Vec3::Y * height,
            Vec3::NEG_Y,
            Vec3::splat(4.0),
        );
        let dull = |color| MaterialDesc {
            ..surface(color, 0.0, 1.0)
        };
        let eye = Vec3::new(0.0, 5.0, 0.0);
        let mut light = [0.0, 0.8].map(|color| {
            let mut stage = floor_under(&studio, trace, dull(color), lamp, eye).unwrap();
            stage.world.scene.tracing.bounce = false;
            studio.shoot(&mut stage, SIZE, 16).unwrap().mean().x
        });
        light[1] -= light[0];
        let want = 0.8 * 4.0 * radius * radius / (radius * radius + height * height);
        near("disc", light[1], want, 0.01);
    }
}

#[test]
fn a_rectangle_shines_as_the_integral_over_it_says() {
    let mut studio = Studio::open().unwrap();
    let mut worst = 0.0_f32;
    for roughness in [0.15_f32, 0.3, 0.5, 0.75, 1.0] {
        for slant in [5.0_f32, 20.0, 50.0, 70.0] {
            let (sin, cos) = slant.to_radians().sin_cos();
            let eye = Vec3::new(-sin, cos, 0.0) * 6.0;
            let at = Vec3::new(sin, cos, 0.15) * 2.5;
            let shape = LampShape::Rect {
                width: 1.6,
                height: 0.9,
            };
            let lamp = Lamp::new(shape, at, -at, Vec3::splat(3.0));
            let mut stage =
                floor_under(&studio, true, surface(0.9, 1.0, roughness), lamp, eye).unwrap();
            stage.world.scene.tracing.bounce = false;
            let got = studio.shoot(&mut stage, SIZE, 16).unwrap().mean().x;
            let v = eye.normalize();
            let single = albedo(v, roughness * roughness);
            let boost = 1.0 + 0.9 * (1.0 / single - 1.0);
            let want = reference(&lamp, v, 0.0, 0.9, roughness) * boost;
            println!(
                "roughness {roughness} at {slant}: {got:.4}, {want:.4}, {:+.2}%",
                (got / want - 1.0) * 100.0
            );
            worst = worst.max((got / want - 1.0).abs());
        }
    }
    assert!(worst < 0.11, "off by {worst}");
}

#[test]
fn a_spot_falls_off_with_the_square_of_distance() {
    let mut studio = Studio::open().unwrap();
    for trace in [false, true] {
        let light = [0.0, 0.8].map(|color| {
            let shape = LampShape::Spot {
                radius: 0.02,
                inner: 0.3,
                outer: 0.5,
            };
            let lamp = Lamp::new(shape, Vec3::Y * 2.0, Vec3::NEG_Y, Vec3::splat(10.0));
            let eye = Vec3::new(0.0, 5.0, 0.0);
            let mut stage =
                floor_under(&studio, trace, surface(color, 0.0, 1.0), lamp, eye).unwrap();
            stage.world.scene.tracing.bounce = false;
            studio.shoot(&mut stage, SIZE, 16).unwrap().mean().x
        });
        near("spot", light[1] - light[0], 0.8 / PI * 10.0 / 4.0, 0.01);
    }
}

#[test]
fn half_a_covered_lamp_gives_half_its_light_and_the_cover_can_move() {
    let mut studio = Studio::open().unwrap();
    let shape = LampShape::Rect {
        width: 1.0,
        height: 1.0,
    };
    let lamp = Lamp::new(shape, Vec3::Y * 4.0, Vec3::NEG_Y, Vec3::splat(20.0));
    let mut scene = bare(&studio, true, dark);
    scene.tracing.bounce = false;
    put(
        &studio,
        &mut scene,
        &plane(40.0, 1),
        surface(0.8, 0.0, 1.0),
        Affine3A::IDENTITY,
    )
    .unwrap();
    let mesh = scene.add_mesh(studio.gpu(), &cube(1.0)).unwrap();
    let look = scene
        .add_material(studio.gpu(), surface(0.5, 0.0, 1.0))
        .unwrap();
    let cover = scene.add_batch(mesh, look, 1, true).unwrap();
    let beside = |x: f32| {
        Instance::new(Affine3A::from_scale_rotation_translation(
            Vec3::new(1.0, 0.1, 1.0),
            Quat::IDENTITY,
            Vec3::new(x, 2.0, 0.0),
        ))
    };
    scene.push_instance(cover, &beside(1.0)).unwrap();
    scene.lamps.push(lamp);
    let mut stage = studio.stage(scene, close_up(Vec3::new(-3.0, 1.5, 0.0), Vec3::ZERO));
    let half = studio.shoot(&mut stage, SIZE, 64).unwrap().mean().x;
    stage
        .world
        .scene
        .set_instance(cover, 0, &beside(4.0))
        .unwrap();
    let open = studio.shoot(&mut stage, SIZE, 64).unwrap().mean().x;
    stage
        .world
        .scene
        .set_instance(cover, 0, &beside(0.0))
        .unwrap();
    let shut = studio.shoot(&mut stage, SIZE, 64).unwrap().mean().x;
    near("half", half, open * 0.5, 0.02);
    assert!(shut < open * 1e-3, "{shut} leaks past a closed cover");
}

#[test]
fn an_even_sky_lights_the_same_with_and_without_rays() {
    let mut studio = Studio::open().unwrap();
    for (metallic, roughness) in [(0.0, 1.0), (0.0, 0.3), (1.0, 0.2), (1.0, 0.8)] {
        let [plain, traced] = [false, true].map(|trace| {
            let mut scene = bare(&studio, trace, |_| Vec3::ONE);
            let ball = uv_sphere(1.0, 128, 64);
            put(
                &studio,
                &mut scene,
                &ball,
                surface(0.6, metallic, roughness),
                Affine3A::IDENTITY,
            )
            .unwrap();
            let mut stage = studio.stage(scene, close_up(Vec3::new(0.0, 0.0, 5.0), Vec3::Z));
            studio.shoot(&mut stage, SIZE, 32).unwrap().mean().x
        });
        near(
            &format!("metallic {metallic} roughness {roughness}"),
            traced,
            plain,
            0.03,
        );
    }
}

#[test]
fn a_mirror_shows_what_glows_outside_the_picture() {
    let mut studio = Studio::open().unwrap();
    let mut scene = bare(&studio, true, dark);
    put(
        &studio,
        &mut scene,
        &plane(40.0, 1),
        surface(1.0, 1.0, 0.03),
        Affine3A::IDENTITY,
    )
    .unwrap();
    let glow = MaterialDesc {
        emissive: [1.0, 0.5, 0.25],
        emissive_strength: 2.0,
        ..surface(0.0, 0.0, 1.0)
    };
    let at = Affine3A::from_translation(Vec3::new(2.0, 2.0, 0.0));
    put(&studio, &mut scene, &uv_sphere(0.5, 64, 32), glow, at).unwrap();
    let mut stage = studio.stage(scene, close_up(Vec3::new(-3.0, 3.0, 0.0), Vec3::ZERO));
    let seen = studio.shoot(&mut stage, SIZE, 16).unwrap().mean();
    near("red", seen.x, 2.0, 0.03);
    near("green", seen.y, 1.0, 0.03);
    near("blue", seen.z, 0.5, 0.03);
}

#[test]
fn a_glowing_ball_lights_the_floor_below_it() {
    let mut studio = Studio::open().unwrap();
    let light = [0.0, 0.8].map(|color| {
        let mut scene = bare(&studio, true, dark);
        let floor = surface(color, 0.0, 1.0);
        put(
            &studio,
            &mut scene,
            &plane(40.0, 1),
            floor,
            Affine3A::IDENTITY,
        )
        .unwrap();
        let glow = MaterialDesc {
            emissive: [1.0; 3],
            emissive_strength: 3.0,
            ..surface(0.0, 0.0, 1.0)
        };
        let at = Affine3A::from_translation(Vec3::Y * 2.0);
        put(&studio, &mut scene, &uv_sphere(1.0, 128, 64), glow, at).unwrap();
        let mut stage = studio.stage(scene, close_up(Vec3::new(-4.0, 1.0, 0.0), Vec3::ZERO));
        studio.shoot(&mut stage, SIZE, 64).unwrap().mean().x
    });
    let under_gloss = 0.96;
    near(
        "ball",
        light[1] - light[0],
        0.8 * 3.0 / 4.0 * under_gloss,
        0.015,
    );
}
