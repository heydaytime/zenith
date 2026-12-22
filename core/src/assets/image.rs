use super::AssetError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageMime {
    Png,
    Jpeg,
    Webp,
}

impl ImageMime {
    pub const ALL: [Self; 3] = [Self::Png, Self::Jpeg, Self::Webp];

    pub const fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }

    pub fn parse(mime: &str) -> Option<Self> {
        let mime = mime.trim();
        Self::ALL
            .into_iter()
            .find(|candidate| candidate.mime().eq_ignore_ascii_case(mime))
    }

    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Some(Self::Jpeg)
        } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
            Some(Self::Webp)
        } else {
            None
        }
    }
}

#[derive(Debug)]
pub enum ImageSource {
    Path(String),
    Bytes {
        label: String,
        bytes: Vec<u8>,
        mime: ImageMime,
    },
}

impl ImageSource {
    pub fn label(&self) -> &str {
        match self {
            Self::Path(path) => path,
            Self::Bytes { label, .. } => label,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DecodeId {
    pub slot: u32,
    pub generation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub struct Decoded {
    pub id: DecodeId,
    pub result: Result<ImageSize, AssetError>,
}

#[derive(Clone, Copy, Debug)]
pub struct ImageDest<'a> {
    pub texture: &'a wgpu::Texture,
    pub layer: u32,
    pub origin: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LayerHandle(pub(super) DecodeId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerState {
    Queued,
    Decoding,
    Decoded,
    Ready,
    Failed,
    Cancelled,
}

#[derive(Debug)]
pub struct LayerRequest<'a> {
    pub source: ImageSource,
    pub texture: &'a wgpu::Texture,
    pub layer: u32,
    pub origin: [u32; 2],
    pub priority: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImageLimits {
    pub max_decodes: u32,
    pub max_uploads_per_frame: u32,
}

impl Default for ImageLimits {
    fn default() -> Self {
        Self {
            max_decodes: 12,
            max_uploads_per_frame: 8,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageStats {
    pub queued: u32,
    pub decoding: u32,
    pub decoded: u32,
    pub uploaded: u64,
    pub failed: u64,
    pub cancelled: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mimes_parse_and_sniff() {
        assert_eq!(ImageMime::parse(" image/WEBP"), Some(ImageMime::Webp));
        assert_eq!(ImageMime::parse("image/jpg"), None);
        assert_eq!(
            ImageMime::sniff(b"\x89PNG\r\n\x1a\nrest"),
            Some(ImageMime::Png)
        );
        assert_eq!(
            ImageMime::sniff(&[0xff, 0xd8, 0xff, 0xe0]),
            Some(ImageMime::Jpeg)
        );
        assert_eq!(
            ImageMime::sniff(b"RIFF\0\0\0\0WEBPVP8 "),
            Some(ImageMime::Webp)
        );
        assert_eq!(ImageMime::sniff(b"GIF89a"), None);
    }
}
