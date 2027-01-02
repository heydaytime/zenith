use zenith_core::glam::{Affine3A, Quat, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl Placement {
    pub fn affine(&self) -> Affine3A {
        Affine3A::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeData {
    pub name: String,
    pub parent: Option<usize>,
    pub rest: Placement,
    pub weights: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkinData {
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<Affine3A>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Easing {
    Step,
    Linear,
    Cubic,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Keys {
    Translation(Vec<Vec3>),
    Rotation(Vec<Quat>),
    Scale(Vec<Vec3>),
    Weights(Vec<f32>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub node: usize,
    pub times: Vec<f32>,
    pub keys: Keys,
    pub easing: Easing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipData {
    pub name: String,
    pub seconds: f32,
    pub channels: Vec<Channel>,
}

trait Blend: Copy {
    fn mix(self, other: Self, share: f32) -> Self;
    fn hermite(values: [Self; 4], weights: [f32; 4]) -> Self;
}

impl Blend for f32 {
    fn mix(self, other: Self, share: f32) -> Self {
        self + (other - self) * share
    }

    fn hermite(values: [Self; 4], weights: [f32; 4]) -> Self {
        values.into_iter().zip(weights).map(|(v, w)| v * w).sum()
    }
}

impl Blend for Vec3 {
    fn mix(self, other: Self, share: f32) -> Self {
        self.lerp(other, share)
    }

    fn hermite(values: [Self; 4], weights: [f32; 4]) -> Self {
        values.into_iter().zip(weights).map(|(v, w)| v * w).sum()
    }
}

impl Blend for Quat {
    fn mix(self, other: Self, share: f32) -> Self {
        self.slerp(other, share)
    }

    fn hermite(values: [Self; 4], weights: [f32; 4]) -> Self {
        let sum = values
            .into_iter()
            .zip(weights)
            .fold(Self::from_xyzw(0.0, 0.0, 0.0, 0.0), |sum, (v, w)| {
                sum + v * w
            });
        sum.normalize()
    }
}

fn sample<T: Blend>(times: &[f32], values: &[T], easing: Easing, time: f32) -> Option<T> {
    sample_by(times, easing, time, |at| values.get(at).copied())
}

fn sample_by<T: Blend>(
    times: &[f32],
    easing: Easing,
    time: f32,
    values: impl Fn(usize) -> Option<T>,
) -> Option<T> {
    let value = |key: usize| match easing {
        Easing::Cubic => values(key * 3 + 1),
        Easing::Step | Easing::Linear => values(key),
    };
    let next = times.partition_point(|key| *key <= time);
    if next == 0 {
        return value(0);
    }
    let from = value(next - 1)?;
    if next == times.len() || easing == Easing::Step {
        return Some(from);
    }
    let to = value(next)?;
    let span = times[next] - times[next - 1];
    let share = (time - times[next - 1]) / span;
    if easing == Easing::Linear {
        return Some(from.mix(to, share));
    }
    let leaving = values((next - 1) * 3 + 2)?;
    let arriving = values(next * 3)?;
    let (squared, cubed) = (share * share, share * share * share);
    Some(T::hermite(
        [from, leaving, to, arriving],
        [
            2.0 * cubed - 3.0 * squared + 1.0,
            (cubed - 2.0 * squared + share) * span,
            3.0 * squared - 2.0 * cubed,
            (cubed - squared) * span,
        ],
    ))
}

impl ClipData {
    pub fn apply(&self, time: f32, pose: &mut Pose) {
        for channel in &self.channels {
            let Some(placement) = pose.placements.get_mut(channel.node) else {
                continue;
            };
            let (times, easing) = (&channel.times, channel.easing);
            match &channel.keys {
                Keys::Translation(keys) => {
                    if let Some(value) = sample(times, keys, easing, time) {
                        placement.translation = value;
                    }
                }
                Keys::Rotation(keys) => {
                    if let Some(value) = sample(times, keys, easing, time) {
                        placement.rotation = value;
                    }
                }
                Keys::Weights(keys) => {
                    let weights = &mut pose.weights[channel.node];
                    let count = weights.len();
                    for (target, weight) in weights.iter_mut().enumerate() {
                        let values = |at: usize| keys.get(at * count + target).copied();
                        if let Some(value) = sample_by(times, easing, time, values) {
                            *weight = value;
                        }
                    }
                }
                Keys::Scale(keys) => {
                    if let Some(value) = sample(times, keys, easing, time) {
                        placement.scale = value;
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    pub placements: Vec<Placement>,
    pub weights: Vec<Vec<f32>>,
}

impl Pose {
    pub fn rest(nodes: &[NodeData]) -> Self {
        Self {
            placements: nodes.iter().map(|node| node.rest).collect(),
            weights: nodes.iter().map(|node| node.weights.clone()).collect(),
        }
    }

    pub fn places(&self, nodes: &[NodeData], places: &mut Vec<Affine3A>) {
        places.clear();
        for (node, placement) in nodes.iter().zip(&self.placements) {
            let local = placement.affine();
            let parent = node.parent.and_then(|parent| places.get(parent)).copied();
            places.push(parent.map_or(local, |parent| parent * local));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn channel(easing: Easing, keys: Keys) -> ClipData {
        ClipData {
            name: "walk".to_owned(),
            seconds: 2.0,
            channels: vec![Channel {
                node: 1,
                times: vec![1.0, 2.0],
                keys,
                easing,
            }],
        }
    }

    fn arm() -> [NodeData; 2] {
        let node = |name: &str, parent, x| NodeData {
            name: name.to_owned(),
            parent,
            rest: Placement {
                translation: Vec3::X * x,
                ..Placement::default()
            },
            weights: vec![0.0; 2],
        };
        [node("shoulder", None, 1.0), node("elbow", Some(0), 2.0)]
    }

    #[test]
    fn a_clip_holds_its_ends_and_blends_between_keys() {
        let keys = vec![Vec3::ZERO, Vec3::X * 4.0];
        for (easing, time, expected) in [
            (Easing::Linear, 0.0, 0.0),
            (Easing::Linear, 1.25, 1.0),
            (Easing::Linear, 9.0, 4.0),
            (Easing::Step, 1.99, 0.0),
        ] {
            let mut pose = Pose::rest(&arm());
            channel(easing, Keys::Translation(keys.clone())).apply(time, &mut pose);
            assert_eq!(
                pose.placements[1].translation.x, expected,
                "{easing:?} {time}"
            );
        }
    }

    #[test]
    fn a_cubic_clip_passes_through_its_keys_with_their_slopes() {
        let flat = Vec3::ZERO;
        let keys = vec![flat, Vec3::ZERO, flat, flat, Vec3::X, flat];
        let clip = channel(Easing::Cubic, Keys::Translation(keys));
        let at = |time| {
            let mut pose = Pose::rest(&arm());
            clip.apply(time, &mut pose);
            pose.placements[1].translation.x
        };
        assert_eq!(at(1.0), 0.0);
        assert!((at(1.5) - 0.5).abs() < 1.0e-6);
        assert!(at(1.1) < 0.05);
        assert_eq!(at(2.0), 1.0);
    }

    #[test]
    fn a_clip_blends_every_morph_weight_on_its_own() {
        let mut pose = Pose::rest(&arm());
        let keys = Keys::Weights(vec![0.0, 1.0, 1.0, 0.5]);
        channel(Easing::Linear, keys).apply(1.5, &mut pose);
        assert_eq!(pose.weights, [vec![0.0, 0.0], vec![0.5, 0.75]]);
    }

    #[test]
    fn a_turned_parent_carries_its_children() {
        let nodes = arm();
        let mut pose = Pose::rest(&nodes);
        pose.placements[0].rotation = Quat::from_rotation_z(FRAC_PI_2);
        let mut places = Vec::new();
        pose.places(&nodes, &mut places);
        let elbow = Vec3::from(places[1].translation);
        assert!(elbow.distance(Vec3::new(1.0, 2.0, 0.0)) < 1.0e-6, "{elbow}");
    }
}
