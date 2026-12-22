use crate::assets::AssetError;
use crate::gpu::{GpuError, GpuFault};
use crate::graph::{GraphError, PassError};
use crate::pipeline::StillCompiling;
use crate::surface::SurfaceError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SlotProblem {
    #[error("has no texture bound")]
    Unbound,
    #[error("shares its texture with slot {0}; bind it its own image to change it alone")]
    Shared(u32),
}

#[derive(Debug, thiserror::Error)]
pub enum ZenithError {
    #[error(transparent)]
    Gpu(#[from] GpuError),
    #[error(transparent)]
    Fault(#[from] GpuFault),
    #[error(transparent)]
    Graph(GraphError),
    #[error(transparent)]
    Pass(#[from] PassError),
    #[error(transparent)]
    Asset(#[from] AssetError),
    #[error(transparent)]
    Surface(#[from] SurfaceError),
    #[error(transparent)]
    Compiling(#[from] StillCompiling),
    #[error("unknown scene `{name}`; enabled scenes: {enabled}")]
    UnknownScene { name: String, enabled: String },
    #[error("scene `{scene}` has no command `{command}`")]
    UnknownCommand {
        scene: &'static str,
        command: String,
    },
    #[error("command `{command}` expects {expected}")]
    BadCommand {
        command: String,
        expected: &'static str,
    },
    #[error("texture slot {slot} {problem}")]
    Slot { slot: u32, problem: SlotProblem },
    #[error("scene `{scene}` has no query `{query}`")]
    UnknownQuery { scene: &'static str, query: String },
}

impl From<GraphError> for ZenithError {
    fn from(error: GraphError) -> Self {
        match error {
            GraphError::Pass(error) => Self::Pass(error),
            GraphError::Gpu(fault) => Self::Fault(fault),
            error => Self::Graph(error),
        }
    }
}
