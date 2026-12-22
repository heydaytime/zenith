use std::f32::consts::{FRAC_PI_2, TAU};

use zenith_core::Gpu;
use zenith_core::glam::{Affine3A, EulerRot, Quat, Vec3};
use zenith_core::mesh::{MeshData, cube};
use zenith_pbr::material::MaterialDesc;
use zenith_pbr::{BatchId, Instance, PbrError, PbrScene};

use crate::rng::Rng;
use crate::shapes;

pub const INSTANCES_MAX: u32 = 32_768;
pub const DESIGNED: u32 = 20_000;
pub const HERO: Vec3 = Vec3::new(0.0, 2.08, 0.0);
pub const MONOLITHS: u32 = 12;
pub const MONOLITH_RADIUS: f32 = 10.5;
pub const MONOLITH_OFFSET: f32 = TAU / 24.0;
pub const CHANNEL_SPAN: (f32, f32) = (3.6, 9.3);
pub const STRANDS: u32 = 3;
pub const SPARK_SPIN: f32 = 0.5;
pub const HELMET_GROUP: u16 = 1;

pub const BASALT: [f32; 3] = [0.03, 0.031, 0.035];
pub const GOLD: [f32; 3] = [1.0, 0.74, 0.36];
pub const EMBER: [f32; 3] = [1.0, 0.4, 0.1];
pub const TEAL: [f32; 3] = [0.16, 0.7, 1.0];

const STRAND_TURNS: f32 = 1.35;
const SPARKS: u32 = 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Slab,
    Pillar,
    Block,
    Rock,
    Shard,
    Spark,
}

const SHAPES: [Shape; 6] = [
    Shape::Slab,
    Shape::Pillar,
    Shape::Block,
    Shape::Rock,
    Shape::Shard,
    Shape::Spark,
];

impl Shape {
    fn index(self) -> usize {
        self as usize
    }

    fn casts_shadows(self) -> bool {
        self != Self::Spark
    }

    fn mesh(self) -> MeshData {
        match self {
            Self::Slab => shapes::rounded_box(0.08, 2),
            Self::Pillar => shapes::obelisk(0.55, 0.05),
            Self::Block => cube(1.0),
            Self::Rock => shapes::icosahedron(),
            Self::Shard => shapes::shard(),
            Self::Spark => shapes::octahedron(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Halo {
    radius: f32,
    width: f32,
    thickness: f32,
    height: f32,
    tilt: (f32, f32),
    speed: f32,
    group: u16,
}

impl Halo {
    fn frame(&self, seconds: f32) -> Affine3A {
        Affine3A::from_translation(Vec3::new(0.0, self.height, 0.0))
            * Affine3A::from_quat(Quat::from_euler(
                EulerRot::XYZ,
                self.tilt.0,
                0.0,
                self.tilt.1,
            ))
            * Affine3A::from_rotation_y(self.speed * seconds)
    }
}

const HALO: Halo = Halo {
    radius: 27.0,
    width: 1.8,
    thickness: 0.25,
    height: 14.0,
    tilt: (0.16, -0.2),
    speed: 0.02,
    group: 5,
};

const CROWN: Halo = Halo {
    radius: 46.0,
    width: 3.5,
    thickness: 0.7,
    height: 27.0,
    tilt: (-0.14, 0.06),
    speed: -0.007,
    group: 7,
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Gimbal {
    radius: f32,
    segments: u32,
    tilt: (f32, f32),
    speed: f32,
    group: u16,
}

impl Gimbal {
    fn frame(&self, seconds: f32) -> Affine3A {
        Affine3A::from_translation(HERO - Vec3::Y * 0.3)
            * Affine3A::from_quat(Quat::from_euler(
                EulerRot::XYZ,
                self.tilt.0,
                0.0,
                self.tilt.1,
            ))
            * Affine3A::from_rotation_y(self.speed * seconds)
    }
}

const GIMBALS: [Gimbal; 2] = [
    Gimbal {
        radius: 2.4,
        segments: 220,
        tilt: (0.3, 0.12),
        speed: 0.12,
        group: 2,
    },
    Gimbal {
        radius: 2.75,
        segments: 250,
        tilt: (-0.22, -0.42),
        speed: -0.08,
        group: 3,
    },
];

const SPARK_GROUP: u16 = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monolith {
    pub angle: f32,
    pub top: f32,
}

pub fn monolith_angle(index: u32) -> f32 {
    index as f32 * TAU / MONOLITHS as f32 + MONOLITH_OFFSET
}

pub fn radial(angle: f32) -> Vec3 {
    Vec3::new(angle.cos(), 0.0, angle.sin())
}

fn facing(angle: f32) -> Quat {
    Quat::from_rotation_y(FRAC_PI_2 - angle)
}

pub fn strand_point(strand: u32, along: f32) -> Vec3 {
    let angle = strand as f32 * TAU / STRANDS as f32 + along * STRAND_TURNS * TAU;
    let radius = 1.45 + 1.5 * along;
    Vec3::new(
        radius * angle.cos(),
        0.2 + 8.2 * along,
        radius * angle.sin(),
    )
}

pub fn spark_frame(seconds: f32) -> Affine3A {
    Affine3A::from_rotation_y(-SPARK_SPIN * seconds)
}

pub fn helmet_frame(seconds: f32) -> Affine3A {
    let bob = 0.035 * (seconds * TAU / 6.0).sin();
    let sway = 0.12 * (seconds * TAU / 11.0).sin();
    Affine3A::from_translation(HERO + Vec3::Y * bob)
        * Affine3A::from_rotation_y(sway)
        * Affine3A::from_translation(-HERO)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Item {
    shape: Shape,
    instance: Instance,
}

#[derive(Debug, Default)]
struct Builder {
    items: Vec<Item>,
}

fn transform(scale: Vec3, rotation: Quat, position: Vec3) -> Affine3A {
    Affine3A::from_scale_rotation_translation(scale, rotation, position)
}

impl Builder {
    fn solid(
        &mut self,
        shape: Shape,
        place: Affine3A,
        color: [f32; 3],
        metallic: f32,
        roughness: f32,
        group: u16,
    ) {
        let mut instance = Instance::new(place);
        instance.group = group;
        instance.base_color = [color[0], color[1], color[2], 1.0];
        instance.metallic = metallic;
        instance.roughness = roughness;
        self.items.push(Item { shape, instance });
    }

    fn glow(&mut self, shape: Shape, place: Affine3A, color: [f32; 3], strength: f32, group: u16) {
        let mut instance = Instance::new(place);
        instance.group = group;
        instance.base_color = [0.0, 0.0, 0.0, 1.0];
        instance.metallic = 0.0;
        instance.roughness = 0.6;
        instance.emissive = color;
        instance.emissive_strength = strength;
        self.items.push(Item { shape, instance });
    }

    fn count(&self) -> u32 {
        self.items.len() as u32
    }
}

fn basalt(rng: &mut Rng, spread: f32) -> [f32; 3] {
    let shade = 1.0 + rng.range(-spread, spread);
    BASALT.map(|channel| channel * shade)
}

fn dais(builder: &mut Builder, rng: &mut Rng) {
    for (inner, outer, height, count) in [(1.42, 2.3, 0.14, 40), (2.36, 3.45, 0.075, 56)] {
        let middle: f32 = f32::midpoint(inner, outer);
        for index in 0..count {
            let angle = (index as f32 + 0.5) / count as f32 * TAU;
            let tangential = TAU * inner / count as f32 * 0.5 - 0.012;
            let lift = height * rng.range(0.94, 1.0);
            builder.solid(
                Shape::Slab,
                transform(
                    Vec3::new(tangential, lift * 0.5, (outer - inner) * 0.5 - 0.01),
                    facing(angle),
                    radial(angle) * middle + Vec3::Y * lift * 0.5,
                ),
                basalt(rng, 0.25),
                0.0,
                rng.range(0.22, 0.4),
                0,
            );
        }
    }
    for (radius, count, color, strength) in [(1.335, 72, EMBER, 7.0), (3.5, 132, TEAL, 2.5)] {
        for index in 0..count {
            let angle = (index as f32 + 0.5) / count as f32 * TAU;
            let half = TAU * radius / count as f32 * 0.42;
            builder.glow(
                Shape::Block,
                transform(
                    Vec3::new(half, 0.006, 0.022),
                    facing(angle),
                    radial(angle) * radius + Vec3::Y * 0.004,
                ),
                color,
                strength,
                0,
            );
        }
    }
}

fn channels(builder: &mut Builder) {
    let (inner, outer) = CHANNEL_SPAN;
    for index in 0..MONOLITHS {
        let angle = monolith_angle(index);
        builder.glow(
            Shape::Block,
            transform(
                Vec3::new(0.026, 0.005, (outer - inner) * 0.5),
                facing(angle),
                radial(angle) * f32::midpoint(inner, outer) + Vec3::Y * 0.004,
            ),
            TEAL,
            2.2,
            0,
        );
    }
}

fn monoliths(builder: &mut Builder, rng: &mut Rng) -> Vec<Monolith> {
    (0..MONOLITHS)
        .map(|index| {
            let angle = monolith_angle(index);
            let out = radial(angle);
            let base = out * MONOLITH_RADIUS;
            let total = rng.range(6.8, 9.6);
            let (width, depth) = (rng.range(0.72, 0.86), rng.range(0.42, 0.5));
            let turn = facing(angle);
            builder.solid(
                Shape::Slab,
                transform(
                    Vec3::new(width * 1.4, 0.22, depth * 1.7),
                    turn,
                    base + Vec3::Y * 0.2,
                ),
                basalt(rng, 0.1),
                0.0,
                0.3,
                0,
            );
            let mut y = 0.42;
            while y < total {
                let height = rng.range(0.55, 1.15).min(total - y + 0.3);
                let taper = 1.0 - 0.2 * y / total;
                let twist = Quat::from_rotation_y(rng.range(-0.05, 0.05));
                let shift = Vec3::new(rng.range(-0.04, 0.04), 0.0, rng.range(-0.03, 0.03));
                builder.solid(
                    Shape::Slab,
                    transform(
                        Vec3::new(
                            width * taper * rng.range(0.95, 1.05),
                            height * 0.5,
                            depth * taper * rng.range(0.95, 1.05),
                        ),
                        turn * twist,
                        base + turn * shift + Vec3::Y * (y + height * 0.5),
                    ),
                    basalt(rng, 0.2),
                    0.0,
                    rng.range(0.3, 0.55),
                    0,
                );
                y += height;
                if y < total {
                    builder.glow(
                        Shape::Block,
                        transform(
                            Vec3::new(width * taper * 0.88, 0.028, depth * taper * 0.88),
                            turn,
                            base + Vec3::Y * (y + 0.028),
                        ),
                        TEAL,
                        rng.range(3.0, 7.0),
                        0,
                    );
                    y += 0.056;
                }
            }
            builder.glow(
                Shape::Block,
                transform(
                    Vec3::new(width * 0.5, 0.012, depth * 0.5),
                    turn,
                    base + Vec3::Y * (y + 0.1),
                ),
                EMBER,
                10.0,
                0,
            );
            let tilt = Quat::from_rotation_z(rng.range(-0.08, 0.08));
            builder.solid(
                Shape::Slab,
                transform(
                    Vec3::new(width * 0.95, 0.32, depth * 1.15),
                    turn * tilt,
                    base + Vec3::Y * (y + 0.75),
                ),
                basalt(rng, 0.1),
                0.0,
                0.35,
                0,
            );
            Monolith { angle, top: y }
        })
        .collect()
}

fn armillary(builder: &mut Builder, rng: &mut Rng) {
    for gimbal in GIMBALS {
        for index in 0..gimbal.segments {
            let angle = (index as f32 + 0.5) / gimbal.segments as f32 * TAU;
            let half = TAU * gimbal.radius / gimbal.segments as f32 * 0.41;
            let place =
                |scale: Vec3| transform(scale, facing(angle), radial(angle) * gimbal.radius);
            if index % 22 == 0 {
                builder.glow(
                    Shape::Block,
                    place(Vec3::new(half * 0.6, 0.016, 0.012)),
                    EMBER,
                    16.0,
                    gimbal.group,
                );
            } else {
                builder.solid(
                    Shape::Block,
                    place(Vec3::new(half, 0.012, 0.008)),
                    GOLD,
                    1.0,
                    rng.range(0.16, 0.28),
                    gimbal.group,
                );
            }
        }
    }
}

fn halo_point(rng: &mut Rng, halo: &Halo) -> Vec3 {
    let angle = rng.range(0.0, TAU);
    let radius = halo.radius + rng.normal() * halo.width;
    radial(angle) * radius + Vec3::Y * rng.normal() * halo.thickness
}

fn rocks(builder: &mut Builder, rng: &mut Rng, halo: &Halo, count: u32, size: (f32, f32)) {
    for _ in 0..count {
        let scale = size.0 * (size.1 / size.0).powf(rng.unit());
        let stretch = Vec3::new(1.0, rng.range(0.6, 1.1), rng.range(0.8, 1.4)) * scale;
        let rotation = Quat::from_axis_angle(rng.direction(), rng.range(0.0, TAU));
        let place = transform(stretch, rotation, halo_point(rng, halo));
        if rng.chance(0.12) {
            builder.solid(
                Shape::Rock,
                place,
                GOLD,
                1.0,
                rng.range(0.3, 0.5),
                halo.group,
            );
        } else {
            let color = basalt(rng, 0.4);
            builder.solid(
                Shape::Rock,
                place,
                color,
                0.0,
                rng.range(0.45, 0.75),
                halo.group,
            );
        }
    }
}

fn debris(builder: &mut Builder, rng: &mut Rng, halo: &Halo, count: u32) {
    for _ in 0..count {
        let scale = 0.03 * (9.0_f32).powf(rng.unit() * rng.unit());
        let stretch = Vec3::new(1.0, rng.range(0.8, 2.0), 1.0) * scale;
        let rotation = Quat::from_axis_angle(rng.direction(), rng.range(0.0, TAU));
        let place = transform(stretch, rotation, halo_point(rng, halo));
        let roll = rng.unit();
        if roll < 0.035 {
            builder.glow(Shape::Shard, place, EMBER, rng.range(8.0, 20.0), halo.group);
        } else if roll < 0.25 {
            builder.solid(
                Shape::Shard,
                place,
                GOLD,
                1.0,
                rng.range(0.2, 0.4),
                halo.group,
            );
        } else {
            let color = basalt(rng, 0.5);
            builder.solid(
                Shape::Shard,
                place,
                color,
                0.0,
                rng.range(0.3, 0.7),
                halo.group,
            );
        }
    }
}

fn colossi(builder: &mut Builder, rng: &mut Rng) {
    let count = 30;
    for index in 0..count {
        let angle = (index as f32 + rng.range(-0.35, 0.35)) / count as f32 * TAU;
        let radius = rng.range(190.0, 320.0);
        let height = rng.range(35.0, 95.0) * if rng.chance(0.15) { 1.6 } else { 1.0 };
        let width = height * rng.range(0.07, 0.12);
        let turn =
            facing(angle + rng.range(-0.4, 0.4)) * Quat::from_rotation_z(rng.range(-0.05, 0.05));
        let base = radial(angle) * radius;
        builder.solid(
            Shape::Pillar,
            transform(
                Vec3::new(width, height * 0.5, width * rng.range(0.6, 0.9)),
                turn,
                base + Vec3::Y * (height * 0.5 - 1.0),
            ),
            basalt(rng, 0.3),
            0.0,
            rng.range(0.5, 0.8),
            0,
        );
        if rng.chance(0.3) {
            builder.glow(
                Shape::Block,
                transform(
                    Vec3::new(width * 0.5, height * 0.004, width * 0.8),
                    turn,
                    base + Vec3::Y * height * rng.range(0.55, 0.85),
                ),
                EMBER,
                rng.range(10.0, 25.0),
                0,
            );
        }
    }
}

fn sparks(builder: &mut Builder, rng: &mut Rng) {
    for index in 0..SPARKS {
        let strand = index % STRANDS;
        let along = rng.unit().powf(1.25);
        let spread = 0.025 + 0.09 * along;
        let jitter = Vec3::new(rng.normal(), rng.normal(), rng.normal()) * spread;
        let size = rng.range(0.006, 0.015) * (1.0 - 0.4 * along);
        let color = Vec3::from(EMBER).lerp(Vec3::from(GOLD), along * 0.8);
        let strength = rng.range(10.0, 26.0) * (1.0 - along).powf(1.2);
        builder.glow(
            Shape::Spark,
            transform(
                Vec3::splat(size),
                Quat::from_axis_angle(rng.direction(), rng.range(0.0, TAU)),
                strand_point(strand, along) + jitter,
            ),
            color.to_array(),
            strength,
            SPARK_GROUP,
        );
    }
}

fn design(rng: &mut Rng) -> (Vec<Item>, Vec<Monolith>) {
    let mut builder = Builder::default();
    dais(&mut builder, rng);
    channels(&mut builder);
    let monoliths = monoliths(&mut builder, rng);
    armillary(&mut builder, rng);
    rocks(&mut builder, rng, &HALO, 110, (0.25, 1.0));
    rocks(&mut builder, rng, &CROWN, 60, (1.0, 4.0));
    colossi(&mut builder, rng);
    sparks(&mut builder, rng);
    debris(&mut builder, rng, &CROWN, 3000);
    let fill = DESIGNED.saturating_sub(builder.count());
    debris(&mut builder, rng, &HALO, fill);
    let extra = INSTANCES_MAX.saturating_sub(builder.count());
    debris(&mut builder, rng, &HALO, extra / 2);
    debris(&mut builder, rng, &CROWN, extra - extra / 2);
    (builder.items, monoliths)
}

#[derive(Debug)]
pub struct Set {
    items: Vec<Item>,
    members: Vec<Vec<u32>>,
    batches: Vec<BatchId>,
    shown: Vec<u32>,
    active: u32,
    monoliths: Vec<Monolith>,
}

impl Set {
    pub fn new(gpu: &Gpu, scene: &mut PbrScene, seed: u64) -> Result<Self, PbrError> {
        let material = scene.add_material(gpu, MaterialDesc::default())?;
        let (items, monoliths) = design(&mut Rng::new(seed));
        let mut members: Vec<Vec<u32>> = vec![Vec::new(); SHAPES.len()];
        for (index, item) in items.iter().enumerate() {
            members[item.shape.index()].push(index as u32);
        }
        let batches = SHAPES
            .iter()
            .zip(&members)
            .map(|(shape, list)| {
                let mesh = scene.add_mesh(gpu, &shape.mesh())?;
                scene.add_batch(
                    mesh,
                    material,
                    (list.len() as u32).max(1),
                    shape.casts_shadows(),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            shown: vec![0; batches.len()],
            items,
            members,
            batches,
            active: 0,
            monoliths,
        })
    }

    pub fn instances(&self) -> u32 {
        self.active
    }

    pub fn designed(&self) -> u32 {
        self.items.len() as u32
    }

    pub fn monoliths(&self) -> &[Monolith] {
        &self.monoliths
    }

    pub fn set_instances(&mut self, scene: &mut PbrScene, count: u32) -> Result<(), PbrError> {
        let count = count.min(self.designed());
        for (batch, list) in self.members.iter().enumerate() {
            let target = list.partition_point(|&index| index < count) as u32;
            let shown = self.shown[batch];
            if target < shown {
                scene.truncate_batch(self.batches[batch], target);
            } else {
                for &index in &list[shown as usize..target as usize] {
                    let item = &self.items[index as usize];
                    scene.push_instance(self.batches[item.shape.index()], &item.instance)?;
                }
            }
            self.shown[batch] = target;
        }
        self.active = count;
        Ok(())
    }

    pub fn animate(scene: &mut PbrScene, seconds: f32) -> Result<(), PbrError> {
        scene.set_group(HELMET_GROUP, helmet_frame(seconds))?;
        for gimbal in GIMBALS {
            scene.set_group(gimbal.group, gimbal.frame(seconds))?;
        }
        for halo in [HALO, CROWN] {
            scene.set_group(halo.group, halo.frame(seconds))?;
        }
        scene.set_group(SPARK_GROUP, spark_frame(seconds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_design_fills_the_instance_budget_with_the_structures_first() {
        let (items, monoliths) = design(&mut Rng::new(0x5eed));
        assert_eq!(items.len() as u32, INSTANCES_MAX);
        assert_eq!(monoliths.len() as u32, MONOLITHS);
        let halo_debris_start = items
            .iter()
            .position(|item| item.instance.group == HALO.group && item.shape == Shape::Shard)
            .unwrap();
        assert!(halo_debris_start < DESIGNED as usize);
        assert!(
            items[..halo_debris_start]
                .iter()
                .any(|item| item.shape == Shape::Pillar)
        );
        assert!(
            items[..halo_debris_start]
                .iter()
                .any(|item| item.shape == Shape::Spark)
        );
        for monolith in &monoliths {
            assert!((6.5..10.0).contains(&monolith.top), "{monolith:?}");
        }
    }

    #[test]
    fn strands_rise_and_widen() {
        let low = strand_point(0, 0.0);
        let high = strand_point(0, 1.0);
        assert!(high.y > low.y + 7.0);
        assert!(Vec3::new(high.x, 0.0, high.z).length() > Vec3::new(low.x, 0.0, low.z).length());
    }
}
