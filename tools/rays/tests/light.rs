use std::f32::consts::PI;

use zenith_core::camera::Camera;
use zenith_core::glam::{Affine3A, Quat, UVec2, Vec3};
use zenith_core::mesh::{MeshData, cube, plane, uv_sphere};
use zenith_pbr::material::{Facing, Glass, MaterialDesc};
use zenith_pbr::{Influence, Instance, Lamp, LampShape, MorphTarget, PbrError, PbrScene};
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

fn dull(color: f32) -> MaterialDesc {
    MaterialDesc {
        reflectance: 0.0,
        ..surface(color, 0.0, 1.0)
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
            let mut stage = floor_under(&studio, trace, dull(color), lamp, eye).unwrap();
            stage.world.scene.tracing.bounce = false;
            studio.shoot(&mut stage, SIZE, 16).unwrap().mean().x
        });
        near("spot", light[1] - light[0], 0.8 / PI * 10.0 / 4.0, 0.01);
    }
}

#[test]
fn a_shine_takes_its_light_from_the_color_under_it() {
    let mut studio = Studio::open().unwrap();
    let lamp = Lamp::new(
        LampShape::Disc { radius: 0.8 },
        Vec3::Y * 1.5,
        Vec3::NEG_Y,
        Vec3::splat(4.0),
    );
    let eye = Vec3::new(0.0, 5.0, 0.0);
    let roughness = 0.6_f32;
    let kept = [0.0, 0.16].map(|reflectance| {
        let light = [0.0, 0.8].map(|color| {
            let look = MaterialDesc {
                reflectance,
                ..surface(color, 0.0, roughness)
            };
            let mut stage = floor_under(&studio, true, look, lamp, eye).unwrap();
            stage.world.scene.tracing.bounce = false;
            studio.shoot(&mut stage, SIZE, 16).unwrap().mean().x
        });
        light[1] - light[0]
    });
    let shine = 0.16 * albedo(Vec3::Y, roughness * roughness);
    near("kept", kept[1], kept[0] * (1.0 - shine), 0.01);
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
fn a_mirrored_box_looks_like_the_box() {
    let mut studio = Studio::open().unwrap();
    for (trace, facing) in [
        (false, Facing::Winding),
        (true, Facing::Winding),
        (true, Facing::Normals),
    ] {
        let light = [1.0, -1.0].map(|side| {
            let mut scene = bare(&studio, trace, |way| Vec3::splat(way.y.max(0.0)));
            let mesh = scene.add_mesh(studio.gpu(), &cube(1.0)).unwrap();
            let look = MaterialDesc {
                facing,
                ..surface(0.6, 0.0, 0.6)
            };
            let look = scene.add_material(studio.gpu(), look).unwrap();
            let batch = scene.add_batch(mesh, look, 1, true).unwrap();
            scene.set_batch_mirrored(batch, side < 0.0);
            let scale = Vec3::new(side, 1.0, 1.0);
            let at = Affine3A::from_scale(scale);
            scene.push_instance(batch, &Instance::new(at)).unwrap();
            let eye = Vec3::new(0.0, 4.0, 1.0);
            let mut stage = studio.stage(scene, close_up(eye, Vec3::Y * 0.5));
            studio.shoot(&mut stage, SIZE, 16).unwrap().mean().x
        });
        assert!(light[0] > 0.05, "the box is {}", light[0]);
        near("mirrored", light[1], light[0], 0.01);
    }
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

fn glassy(roughness: f32, glass: Glass) -> MaterialDesc {
    MaterialDesc {
        glass: Some(glass),
        ..surface(1.0, 0.0, roughness)
    }
}

fn panel(across: f32, thick: f32, at: Vec3) -> Affine3A {
    Affine3A::from_scale_rotation_translation(
        Vec3::new(across, thick, across) * 0.5,
        Quat::IDENTITY,
        at,
    )
}

#[test]
fn clear_glass_vanishes_under_an_even_sky() {
    let mut studio = Studio::open().unwrap();
    for (roughness, thickness, height) in [
        (0.0, 1.0, 0.0),
        (0.0, 1.0, 0.7),
        (0.3, 1.0, 0.4),
        (0.0, 0.0, 0.7),
    ] {
        let mut scene = bare(&studio, true, |_| Vec3::ONE);
        let glass = Glass {
            thickness,
            ..Glass::default()
        };
        let ball = uv_sphere(1.0, 256, 128);
        let look = glassy(roughness, glass);
        put(&studio, &mut scene, &ball, look, Affine3A::IDENTITY).unwrap();
        let eye = Vec3::new(0.0, height, 5.0);
        let mut stage = studio.stage(scene, close_up(eye, Vec3::Y * height));
        let seen = studio.shoot(&mut stage, SIZE, 32).unwrap().mean().x;
        let what = format!("roughness {roughness}, thickness {thickness}, height {height}");
        near(&what, seen, 1.0, 0.02);
    }
}

#[test]
fn glass_takes_its_color_from_its_depth() {
    let mut studio = Studio::open().unwrap();
    let mut scene = bare(&studio, true, dark);
    let glow = MaterialDesc {
        emissive: [1.0; 3],
        emissive_strength: 2.0,
        ..surface(0.0, 0.0, 1.0)
    };
    put(
        &studio,
        &mut scene,
        &cube(1.0),
        glow,
        panel(9.0, 0.1, Vec3::Y * -2.0),
    )
    .unwrap();
    let glass = Glass {
        depth_color: [0.9, 0.5, 0.2],
        color_depth: 1.0,
        ..Glass::default()
    };
    let slab = panel(4.0, 2.0, Vec3::ZERO);
    put(&studio, &mut scene, &cube(1.0), glassy(0.0, glass), slab).unwrap();
    let mut stage = studio.stage(scene, close_up(Vec3::Y * 6.0, Vec3::ZERO));
    let seen = studio.shoot(&mut stage, SIZE, 64).unwrap().mean();
    for (what, got, kept) in [
        ("red", seen.x, 0.9_f32),
        ("green", seen.y, 0.5),
        ("blue", seen.z, 0.2),
    ] {
        let (lost, kept) = (0.04, kept * kept);
        let want = 2.0 * (1.0 - lost) * (1.0 - lost) * kept / (1.0 - lost * lost * kept * kept);
        near(what, got, want, 0.02);
    }
}

#[test]
fn a_glass_ball_turns_the_view_upside_down() {
    let mut studio = Studio::open().unwrap();
    let mut scene = bare(&studio, true, dark);
    for (color, height) in [([1.0, 0.0, 0.0], 5.0), ([0.0, 0.0, 1.0], -5.0)] {
        let glow = MaterialDesc {
            emissive: color,
            ..surface(0.0, 0.0, 1.0)
        };
        let wall = Affine3A::from_scale_rotation_translation(
            Vec3::new(10.0, 5.0, 0.1),
            Quat::IDENTITY,
            Vec3::new(0.0, height, -6.0),
        );
        put(&studio, &mut scene, &cube(1.0), glow, wall).unwrap();
    }
    let ball = uv_sphere(1.0, 256, 128);
    let look = glassy(0.0, Glass::default());
    put(&studio, &mut scene, &ball, look, Affine3A::IDENTITY).unwrap();
    let eye = Vec3::new(0.0, 0.5, 8.0);
    let mut stage = studio.stage(scene, close_up(eye, Vec3::Y * 0.5));
    let seen = studio.shoot(&mut stage, SIZE, 32).unwrap().mean();
    println!("looking above the middle: {seen}");
    assert!(seen.z > 0.85 && seen.x < 0.1, "{seen}");
}

#[test]
fn colored_glass_throws_a_colored_shadow() {
    let mut studio = Studio::open().unwrap();
    let mut light = [None, Some(0.0), Some(1.0)].map(|pane| {
        let mut scene = bare(&studio, true, dark);
        scene.tracing.bounce = false;
        scene.sun.illuminance = 3.0;
        scene.sun.direction = Vec3::Y;
        let floor = surface(0.8, 0.0, 1.0);
        put(
            &studio,
            &mut scene,
            &plane(40.0, 1),
            floor,
            Affine3A::IDENTITY,
        )
        .unwrap();
        if let Some(thickness) = pane {
            let glass = Glass {
                thickness,
                depth_color: [0.8, 0.4, 0.1],
                color_depth: 0.5,
                ..Glass::default()
            };
            let (mesh, at) = if thickness > 0.0 {
                (cube(1.0), panel(4.0, 0.5, Vec3::Y * 2.0))
            } else {
                (plane(4.0, 1), Affine3A::from_translation(Vec3::Y * 2.0))
            };
            let look = MaterialDesc {
                base_color: [1.0, 0.5, 0.25, 1.0],
                ..glassy(0.0, glass)
            };
            put(&studio, &mut scene, &mesh, look, at).unwrap();
        }
        let mut stage = studio.stage(scene, close_up(Vec3::new(-5.0, 2.0, 0.0), Vec3::ZERO));
        studio.shoot(&mut stage, SIZE, 16).unwrap().mean()
    });
    let open = light[0];
    light[1] /= open;
    light[2] /= open;
    let pane = 0.96 / 1.04;
    near("thin red", light[1].x, pane, 0.01);
    near("thin blue", light[1].z, 0.25 * pane, 0.01);
    near("solid red", light[2].x, 0.8 * 0.96 * 0.96, 0.01);
    near("solid blue", light[2].z, 0.1 * 0.25 * 0.96 * 0.96, 0.01);
}

#[test]
fn a_pane_tints_what_is_behind_it() {
    let mut studio = Studio::open().unwrap();
    for (trace, blended, panes) in [(true, false, 1), (true, true, 1), (false, true, 2)] {
        let mut scene = bare(&studio, trace, dark);
        let glow = MaterialDesc {
            emissive: [1.0; 3],
            emissive_strength: 2.0,
            ..surface(0.0, 0.0, 1.0)
        };
        let wall = panel(9.0, 0.1, Vec3::Y * -2.0);
        put(&studio, &mut scene, &cube(1.0), glow, wall).unwrap();
        for height in 0..panes {
            let tint = [1.0, 0.5, 0.25];
            let glass = Glass {
                thickness: 0.0,
                depth_color: if blended { tint } else { [1.0; 3] },
                blended,
                ..Glass::default()
            };
            let [red, green, blue] = if blended { [0.2; 3] } else { tint };
            let look = MaterialDesc {
                base_color: [red, green, blue, 1.0],
                ..glassy(0.0, glass)
            };
            let at = Affine3A::from_translation(Vec3::Y * height as f32);
            put(&studio, &mut scene, &plane(4.0, 1), look, at).unwrap();
        }
        let mut stage = studio.stage(scene, close_up(Vec3::Y * 6.0, Vec3::ZERO));
        let seen = studio.shoot(&mut stage, SIZE, 16).unwrap().mean();
        let kept = [1.0, 0.5, 0.25].map(|tint: f32| 2.0 * (tint * 0.96 / 1.04).powi(panes));
        let what = format!("traced {trace}, blended {blended}, {panes} panes");
        near(&format!("{what}, red"), seen.x, kept[0], 0.01);
        near(&format!("{what}, green"), seen.y, kept[1], 0.01);
        near(&format!("{what}, blue"), seen.z, kept[2], 0.01);
    }
}

#[test]
fn a_morphed_mesh_moves_its_shadow_and_carries_on_through_a_skin() {
    let mut studio = Studio::open().unwrap();
    let eye = Vec3::new(0.0, 1.0, 5.0);
    let lit_floor = |studio: &Studio| {
        let mut scene = bare(studio, true, dark);
        scene.tracing.bounce = false;
        scene.sun.illuminance = 3.0;
        scene.sun.direction = Vec3::Y;
        let floor = surface(0.8, 0.0, 1.0);
        put(
            studio,
            &mut scene,
            &plane(40.0, 1),
            floor,
            Affine3A::IDENTITY,
        )
        .unwrap();
        scene
    };
    let mut bare_floor = studio.stage(lit_floor(&studio), close_up(eye, Vec3::ZERO));
    let open = studio.shoot(&mut bare_floor, SIZE, 16).unwrap().mean().x;
    for skinned in [false, true] {
        let mut scene = lit_floor(&studio);
        let gpu = studio.gpu();
        let cover = cube(1.0);
        let rest = scene.add_mesh(gpu, &cover).unwrap();
        let aside = MorphTarget {
            positions: vec![[6.0, 0.0, 0.0]; cover.vertices.len()],
            normals: Vec::new(),
        };
        let morph = scene.add_morph(gpu, rest, &cover, &[aside]).unwrap();
        let morphed = scene.add_morphed_mesh(gpu, morph).unwrap();
        let whole = Influence {
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        };
        let mesh = if skinned {
            let skin = scene
                .add_skin(gpu, rest, &cover, &vec![whole; cover.vertices.len()])
                .unwrap();
            let joints = scene.add_joints(1).unwrap();
            let lift = Affine3A::from_translation(Vec3::Y * 3.0);
            scene.set_joints(joints, &[lift]).unwrap();
            scene.add_skinned_morph(gpu, skin, joints, morphed).unwrap()
        } else {
            morphed
        };
        let look = scene.add_material(gpu, surface(0.5, 0.0, 1.0)).unwrap();
        let batch = scene.add_batch(mesh, look, 1, true).unwrap();
        let up = if skinned { 0.0 } else { 3.0 };
        scene
            .push_instance(
                batch,
                &Instance::new(Affine3A::from_translation(Vec3::Y * up)),
            )
            .unwrap();
        let mut stage = studio.stage(scene, close_up(eye, Vec3::ZERO));
        let seen = [0.0, 1.0, 0.0].map(|weight| {
            let scene = &mut stage.world.scene;
            scene.set_morph(studio.gpu(), morphed, &[weight]).unwrap();
            studio.shoot(&mut stage, SIZE, 16).unwrap().mean().x
        });
        println!("skinned {skinned}: covered, aside, covered again: {seen:?}");
        assert!(seen[0] < 1e-3 && seen[2] < 1e-3, "{seen:?}");
        near("aside", seen[1], open, 0.001);
    }
}
