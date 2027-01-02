use zenith_core::ZenithError;
use zenith_core::assets::AssetError;
use zenith_core::graph::PassError;

use crate::hdr::HdrError;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum PbrError {
    #[error(
        "the {what} pool is full: {requested} requested, {free} free; raise PbrConfig's capacity"
    )]
    PoolFull {
        what: &'static str,
        requested: u32,
        free: u32,
    },
    #[error("too many {what}: the limit is {max}; raise it in PbrConfig")]
    TooMany { what: &'static str, max: u32 },
    #[error(
        "instance budget exhausted: {requested} requested, {free} free; raise PbrConfig::max_instances"
    )]
    InstanceBudget { requested: u32, free: u32 },
    #[error("the batch is full at {capacity} instances")]
    BatchFull { capacity: u32 },
    #[error("instance {index} does not exist; the batch holds {count}")]
    NoInstance { index: u32, count: u32 },
    #[error("{count} lights exceed the limit of {max}; raise PbrConfig::max_lights")]
    TooManyLights { count: usize, max: u32 },
    #[error("a skin of {vertices} vertices was given {influences} influences")]
    InfluenceCount { vertices: u32, influences: u32 },
    #[error("the skeleton has {expected} joints but {given} were given")]
    JointCount { expected: u32, given: u32 },
    #[error("a morph target of a mesh of {vertices} vertices was given {given}")]
    MorphTarget { vertices: u32, given: u32 },
    #[error("the mesh has {expected} morph targets but {given} weights were given")]
    MorphWeights { expected: u32, given: u32 },
    #[error("the material was added with {expected} program rows but given {given}")]
    ProgramRows { expected: u32, given: u32 },
    #[error("environment `{path}`: {source}")]
    Environment { path: String, source: HdrError },
    #[error("environment `{path}` failed to load: {source}")]
    EnvironmentAsset { path: String, source: AssetError },
}

impl From<PbrError> for ZenithError {
    fn from(error: PbrError) -> Self {
        match error {
            PbrError::EnvironmentAsset { source, .. } => Self::Asset(source),
            PbrError::Environment { path, source } => Self::Asset(AssetError::Decode {
                path,
                message: source.to_string(),
            }),
            other => Self::Pass(PassError::Failed {
                pass: "pbr",
                message: other.to_string(),
            }),
        }
    }
}
