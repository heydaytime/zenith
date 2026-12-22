mod budget;
mod cache;
mod compressed;
mod finalize;
mod pyramid;
mod table;
mod texture;

pub use budget::{BudgetPlan, MIN_PAGES, PageGeometry};
pub use cache::{Arrival, Cache, CacheLimits, CacheStats, LoadStatus, TileLoader};
pub use compressed::{PageCodec, PageDecoder};
pub use pyramid::{MAX_LEVELS, Pyramid, TileId};
pub use table::{NO_PAGE, PageTable};
pub use texture::{VirtualTexture, VtConfig, VtStats};

use zenith_core::ZenithError;
use zenith_core::assets::AssetError;
use zenith_core::graph::PassError;
use zenith_core::pipeline::StillCompiling;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StreamError {
    #[error("invalid tile pyramid: {0}")]
    Pyramid(String),
    #[error(
        "a budget of {budget} bytes cannot hold the page pool; it needs at least {needed} bytes"
    )]
    BudgetTooSmall { budget: u64, needed: u64 },
    #[error("tile `{path}` did not load: {}", .error.as_ref().map_or_else(|| "it was dropped".to_owned(), ToString::to_string))]
    Load {
        path: String,
        error: Option<AssetError>,
    },
    #[error("page `{path}` is not a valid compressed page: {message}")]
    Page { path: String, message: String },
    #[error(transparent)]
    Compiling(#[from] StillCompiling),
}

impl From<StreamError> for ZenithError {
    fn from(error: StreamError) -> Self {
        match error {
            StreamError::Load {
                error: Some(error), ..
            } => Self::Asset(error),
            StreamError::Compiling(error) => Self::Compiling(error),
            other => Self::Pass(PassError::Failed {
                pass: "zenith-stream",
                message: other.to_string(),
            }),
        }
    }
}
