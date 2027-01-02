use zenith_core::ZenithError;
use zenith_core::assets::AssetError;
use zenith_pbr::PbrError;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum GltfError {
    #[error("`{path}` failed to load: {source}")]
    Asset { path: String, source: AssetError },
    #[error("`{path}` is not valid glTF: {message}")]
    Parse { path: String, message: String },
    #[error("`{path}` references the binary chunk but has none")]
    MissingBlob { path: String },
    #[error("`{path}`: bad data URI: {reason}")]
    DataUri { path: String, reason: &'static str },
    #[error("`{path}`: buffer {buffer} holds {actual} bytes but declares {expected}")]
    BufferTooShort {
        path: String,
        buffer: usize,
        expected: usize,
        actual: usize,
    },
    #[error("`{path}`: mesh {mesh} primitive {primitive} has no positions")]
    MissingPositions {
        path: String,
        mesh: usize,
        primitive: usize,
    },
    #[error(
        "`{path}`: mesh {mesh} primitive {primitive} draws {mode}; only triangles, strips and fans render"
    )]
    UnsupportedMode {
        path: String,
        mesh: usize,
        primitive: usize,
        mode: String,
    },
    #[error("`{path}`: mesh {mesh} primitive {primitive} indexes vertex {index} of {count}")]
    IndexOutOfRange {
        path: String,
        mesh: usize,
        primitive: usize,
        index: u32,
        count: usize,
    },
    #[error("`{path}`: material {material} samples UV set {set}; only UV set 0 is supported")]
    TexCoordSet {
        path: String,
        material: usize,
        set: u32,
    },
    #[error("`{path}`: image {image} is a data URI without a MIME type")]
    ImageMime { path: String, image: usize },
    #[error("`{path}`: {what} in the skin or animation {index} does not fit the model")]
    BadSkin {
        path: String,
        index: usize,
        what: &'static str,
    },
    #[error("`{path}` has no scene to instantiate")]
    NoScene { path: String },
    #[error(transparent)]
    Pbr(#[from] PbrError),
}

impl From<GltfError> for ZenithError {
    fn from(error: GltfError) -> Self {
        match error {
            GltfError::Asset { source, .. } => Self::Asset(source),
            GltfError::Pbr(pbr) => pbr.into(),
            other => Self::Asset(AssetError::Decode {
                path: other.path().to_owned(),
                message: other.to_string(),
            }),
        }
    }
}

impl GltfError {
    pub fn path(&self) -> &str {
        match self {
            Self::Asset { path, .. }
            | Self::Parse { path, .. }
            | Self::MissingBlob { path }
            | Self::DataUri { path, .. }
            | Self::BufferTooShort { path, .. }
            | Self::MissingPositions { path, .. }
            | Self::UnsupportedMode { path, .. }
            | Self::IndexOutOfRange { path, .. }
            | Self::TexCoordSet { path, .. }
            | Self::BadSkin { path, .. }
            | Self::ImageMime { path, .. }
            | Self::NoScene { path } => path,
            Self::Pbr(_) => "",
        }
    }
}
