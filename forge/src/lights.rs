use zenith_core::Gpu;
use zenith_core::glam::{Affine3A, Quat, Vec3};
use zenith_core::mesh::uv_sphere;
use zenith_pbr::clusters::PointLight;
use zenith_pbr::material::MaterialDesc;
use zenith_pbr::{BatchId, Instance, PbrError, PbrScene};

use crate::rng::Rng;
use crate::set::{
    CHANNEL_SPAN, EMBER, GOLD, HERO, MONOLITH_RADIUS, Monolith, STRANDS, TEAL, monolith_angle,
    radial, spark_frame, strand_point,
};
use crate::shots::{BACK, FRONT};

pub const LIGHTS_MAX: u32 = 1024;
pub const MARKER_GROUP: u16 = 0;

const EMBER_RISE: f32 = 0.045;
const RIVULET_SPEED: f32 = 0.11;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Path {
    Fixed { position: Vec3 },
    Ember { strand: u32, offset: Vec3 },
    Rivulet { channel: u32, lane: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Source {
    path: Path,
    phase: f32,
    color: Vec3,
    intensity: f32,
    reach: f32,
    marker: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    position: Vec3,
    heading: Vec3,
    fade: f32,
}

fn fixed(position: Vec3, color: [f32; 3], intensity: f32, reach: f32) -> Source {
    Source {
        path: Path::Fixed { position },
        phase: 0.0,
        color: Vec3::from(color),
        intensity,
        reach,
        marker: 0.0,
    }
}

fn sources(monoliths: &[Monolith], rng: &mut Rng) -> Vec<Source> {
    let mut list = vec![
        fixed(
            HERO + radial(FRONT - 0.5) * 3.0 + Vec3::Y * 1.8,
            [0.86, 0.92, 1.0],
            40.0,
            10.0,
        ),
        fixed(
            HERO + radial(BACK + 0.7) * 1.8 + Vec3::Y * 0.8,
            TEAL,
            18.0,
            4.5,
        ),
        fixed(HERO - Vec3::Y * 0.55, EMBER, 4.0, 2.4),
    ];
    for monolith in monoliths {
        let out = radial(monolith.angle);
        list.push(fixed(
            out * (MONOLITH_RADIUS - 1.1) + Vec3::Y * 0.3,
            TEAL,
            3.0,
            4.0,
        ));
        list.push(fixed(
            out * MONOLITH_RADIUS + Vec3::Y * (monolith.top + 0.25),
            EMBER,
            3.0,
            2.6,
        ));
    }
    let mut index = 0u32;
    while list.len() < LIGHTS_MAX as usize {
        let source = if index.is_multiple_of(3) {
            let along = rng.unit();
            let color = Vec3::from(EMBER).lerp(Vec3::from(GOLD), rng.range(0.0, 0.5));
            Source {
                path: Path::Ember {
                    strand: index % STRANDS,
                    offset: Vec3::new(rng.normal(), rng.normal(), rng.normal()) * 0.07,
                },
                phase: along,
                color,
                intensity: rng.range(0.6, 1.3),
                reach: rng.range(0.7, 1.1),
                marker: rng.range(0.004, 0.008),
            }
        } else {
            Source {
                path: Path::Rivulet {
                    channel: index % monoliths.len().max(1) as u32,
                    lane: rng.range(-0.02, 0.02),
                },
                phase: rng.unit(),
                color: Vec3::from(TEAL),
                intensity: rng.range(0.7, 1.3),
                reach: rng.range(1.0, 1.5),
                marker: 0.007,
            }
        };
        list.push(source);
        index += 1;
    }
    list
}

fn ramp(along: f32, edge: f32) -> f32 {
    (along / edge).min((1.0 - along) / edge).clamp(0.0, 1.0)
}

fn place(source: &Source, seconds: f32) -> Placed {
    match source.path {
        Path::Fixed { position } => Placed {
            position,
            heading: Vec3::Y,
            fade: 1.0,
        },
        Path::Ember { strand, offset } => {
            let along = (source.phase + seconds * EMBER_RISE).fract();
            let spin = spark_frame(seconds);
            let local = strand_point(strand, along) + offset * (1.0 + 3.0 * along);
            let ahead = strand_point(strand, (along + 0.004).min(1.0)) + offset;
            let position = spin.transform_point3(local);
            Placed {
                position,
                heading: (spin.transform_point3(ahead) - position).normalize_or(Vec3::Y),
                fade: ramp(along, 0.08) * (1.0 - along * 0.6),
            }
        }
        Path::Rivulet { channel, lane } => {
            let along = (source.phase + seconds * RIVULET_SPEED).fract();
            let (inner, outer) = CHANNEL_SPAN;
            let angle = monolith_angle(channel);
            let out = radial(angle);
            let side = Vec3::new(-out.z, 0.0, out.x);
            Placed {
                position: out * (outer - (outer - inner) * along) + side * lane + Vec3::Y * 0.05,
                heading: -out,
                fade: ramp(along, 0.12),
            }
        }
    }
}

fn marker_transform(source: &Source, placed: &Placed) -> Affine3A {
    let stretch = match source.path {
        Path::Fixed { .. } => Vec3::ZERO,
        Path::Ember { .. } => Vec3::new(1.0, 4.0, 1.0) * source.marker,
        Path::Rivulet { .. } => Vec3::new(0.7, 5.0, 0.45) * source.marker,
    };
    Affine3A::from_scale_rotation_translation(
        stretch,
        Quat::from_rotation_arc(Vec3::Y, placed.heading),
        placed.position,
    )
}

#[derive(Debug)]
pub struct Rig {
    sources: Vec<Source>,
    markers: BatchId,
}

impl Rig {
    pub fn new(
        gpu: &Gpu,
        scene: &mut PbrScene,
        monoliths: &[Monolith],
        seed: u64,
    ) -> Result<Self, PbrError> {
        let sphere = scene.add_mesh(gpu, &uv_sphere(1.0, 10, 6))?;
        let material = scene.add_material(
            gpu,
            MaterialDesc {
                base_color: [0.0, 0.0, 0.0, 1.0],
                metallic: 0.0,
                roughness: 1.0,
                ..MaterialDesc::default()
            },
        )?;
        let markers = scene.add_batch(sphere, material, LIGHTS_MAX, false)?;
        Ok(Self {
            sources: sources(monoliths, &mut Rng::new(seed)),
            markers,
        })
    }

    pub fn set_lights(
        &self,
        scene: &mut PbrScene,
        count: u32,
        seconds: f32,
        glow: f32,
    ) -> Result<(), PbrError> {
        let count = count.min(LIGHTS_MAX) as usize;
        scene.lights.truncate(count);
        let markers = scene.batch(self.markers).count as usize;
        if markers > count {
            scene.truncate_batch(self.markers, count as u32);
        }
        for (index, source) in self.sources.iter().take(count).enumerate() {
            let placed = place(source, seconds);
            let light = PointLight::new(
                placed.position,
                source.color,
                source.intensity * placed.fade,
                source.reach,
            )
            .with_source_radius(source.marker * 1.5);
            if index < scene.lights.len() {
                scene.lights[index] = light;
            } else {
                scene.lights.push(light);
            }
            let mut marker = Instance::new(marker_transform(source, &placed));
            marker.group = MARKER_GROUP;
            marker.base_color = [0.0, 0.0, 0.0, 1.0];
            marker.metallic = 0.0;
            marker.emissive = source.color.to_array();
            marker.emissive_strength = glow * placed.fade * source.intensity;
            if index < markers {
                scene.set_instance(self.markers, index as u32, &marker)?;
            } else {
                scene.push_instance(self.markers, &marker)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rivulets_flow_inward_along_their_channels() {
        let source = Source {
            path: Path::Rivulet {
                channel: 2,
                lane: 0.0,
            },
            phase: 0.1,
            color: Vec3::ONE,
            intensity: 1.0,
            reach: 1.0,
            marker: 0.01,
        };
        let early = place(&source, 0.0).position;
        let later = place(&source, 2.0).position;
        assert!(later.length() < early.length());
        let direction = radial(monolith_angle(2));
        assert!(early.normalize().dot(direction) > 0.99);
        assert!(later.normalize().dot(direction) > 0.99);
    }

    #[test]
    fn embers_ride_upward() {
        let source = Source {
            path: Path::Ember {
                strand: 1,
                offset: Vec3::ZERO,
            },
            phase: 0.2,
            color: Vec3::ONE,
            intensity: 1.0,
            reach: 1.0,
            marker: 0.01,
        };
        assert!(place(&source, 3.0).position.y > place(&source, 0.0).position.y + 0.5);
    }
}
