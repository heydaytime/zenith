use zenith_core::ZenithError;
use zenith_core::graph::PassError;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FxError {
    #[error("particle count {requested} is outside 1..={max}")]
    Count { requested: u32, max: u32 },
    #[error("the device grants {limit} = {granted}; zenith-fx needs at least {needed}")]
    Limit {
        limit: &'static str,
        granted: u64,
        needed: u64,
    },
    #[error("a force set holds at most {max} forces")]
    TooManyForces { max: usize },
    #[error("a splat pass takes at most {max} haze levels, got {requested}")]
    HazeLevels { requested: usize, max: usize },
    #[error("a colour ramp needs 1..={max} stops in ascending order, got {stops}")]
    Ramp { stops: usize, max: usize },
}

impl From<FxError> for ZenithError {
    fn from(error: FxError) -> Self {
        Self::Pass(PassError::Failed {
            pass: "zenith-fx",
            message: error.to_string(),
        })
    }
}
