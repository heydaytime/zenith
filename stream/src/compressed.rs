use ruzstd::decoding::FrameDecoder;
use zenith_core::wgpu;

use crate::{PageGeometry, StreamError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageCodec {
    Bc7,
    Astc,
    Etc2,
}

impl PageCodec {
    pub const PREFERENCE: [Self; 3] = [Self::Bc7, Self::Astc, Self::Etc2];

    pub fn pick(features: wgpu::Features) -> Option<Self> {
        Self::PREFERENCE
            .into_iter()
            .find(|codec| features.contains(codec.feature()))
    }

    pub fn feature(self) -> wgpu::Features {
        match self {
            Self::Bc7 => wgpu::Features::TEXTURE_COMPRESSION_BC,
            Self::Astc => wgpu::Features::TEXTURE_COMPRESSION_ASTC,
            Self::Etc2 => wgpu::Features::TEXTURE_COMPRESSION_ETC2,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Bc7 => "bc7",
            Self::Astc => "astc",
            Self::Etc2 => "etc2",
        }
    }

    pub fn format(self) -> wgpu::TextureFormat {
        match self {
            Self::Bc7 => wgpu::TextureFormat::Bc7RgbaUnormSrgb,
            Self::Astc => wgpu::TextureFormat::Astc {
                block: wgpu::AstcBlock::B4x4,
                channel: wgpu::AstcChannel::UnormSrgb,
            },
            Self::Etc2 => wgpu::TextureFormat::Etc2Rgb8UnormSrgb,
        }
    }

    pub fn block_bytes(self) -> u32 {
        match self {
            Self::Bc7 | Self::Astc => 16,
            Self::Etc2 => 8,
        }
    }

    fn container_format(self) -> ktx2::Format {
        match self {
            Self::Bc7 => ktx2::Format::BC7_SRGB_BLOCK,
            Self::Astc => ktx2::Format::ASTC_4x4_SRGB_BLOCK,
            Self::Etc2 => ktx2::Format::ETC2_R8G8B8_SRGB_BLOCK,
        }
    }

    pub fn page_bytes(self, geometry: PageGeometry) -> u64 {
        let block = u64::from(self.block_bytes());
        (0..geometry.mips)
            .map(|mip| {
                let blocks = u64::from((geometry.page_px() >> mip).div_ceil(4));
                blocks * blocks * block
            })
            .sum()
    }
}

pub struct PageDecoder {
    frame: FrameDecoder,
    levels: Vec<Vec<u8>>,
}

impl std::fmt::Debug for PageDecoder {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PageDecoder")
            .field(
                "levels",
                &self.levels.iter().map(Vec::len).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

impl Default for PageDecoder {
    fn default() -> Self {
        Self {
            frame: FrameDecoder::new(),
            levels: Vec::new(),
        }
    }
}

fn invalid(path: &str, message: impl std::fmt::Display) -> StreamError {
    StreamError::Page {
        path: path.to_owned(),
        message: message.to_string(),
    }
}

impl PageDecoder {
    pub fn decode(
        &mut self,
        path: &str,
        bytes: &[u8],
        codec: PageCodec,
        geometry: PageGeometry,
    ) -> Result<(), StreamError> {
        let reader =
            ktx2::Reader::new(bytes).map_err(|error| invalid(path, format!("{error:?}")))?;
        let header = reader.header();
        if header.format != Some(codec.container_format()) {
            return Err(invalid(
                path,
                format!("format {:?} is not {}", header.format, codec.name()),
            ));
        }
        let page = geometry.page_px();
        if (header.pixel_width, header.pixel_height) != (page, page)
            || header.level_count != geometry.mips
            || header.layer_count > 1
            || header.face_count != 1
        {
            return Err(invalid(
                path,
                format!(
                    "{}x{} with {} levels is not a {page}x{page} page with {} levels",
                    header.pixel_width, header.pixel_height, header.level_count, geometry.mips
                ),
            ));
        }
        let zstd = match header.supercompression_scheme {
            None => false,
            Some(ktx2::SupercompressionScheme::Zstandard) => true,
            Some(other) => return Err(invalid(path, format!("supercompression {other:?}"))),
        };
        self.levels.resize_with(geometry.mips as usize, Vec::new);
        for ((mip, level), out) in reader.levels().enumerate().zip(&mut self.levels) {
            let blocks = (page >> mip).div_ceil(4) as usize;
            let block = codec.block_bytes() as usize;
            let expected = blocks * blocks * block;
            if level.uncompressed_byte_length != expected as u64 {
                return Err(invalid(
                    path,
                    format!(
                        "level {mip} holds {} bytes, not {expected}",
                        level.uncompressed_byte_length
                    ),
                ));
            }
            out.resize(expected, 0);
            if zstd {
                let written = self
                    .frame
                    .decode_all(level.data, out)
                    .map_err(|error| invalid(path, format!("level {mip}: {error}")))?;
                if written != expected {
                    return Err(invalid(
                        path,
                        format!("level {mip} decompressed to {written} bytes, not {expected}"),
                    ));
                }
            } else if level.data.len() == expected {
                out.copy_from_slice(level.data);
            } else {
                return Err(invalid(path, format!("level {mip} is truncated")));
            }
        }
        Ok(())
    }

    pub fn upload(
        &self,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        layer: u32,
        codec: PageCodec,
    ) {
        let block = codec.block_bytes();
        for (mip, data) in (0_u32..).zip(&self.levels) {
            let size = texture
                .size()
                .mip_level_size(mip, wgpu::TextureDimension::D2)
                .physical_size(codec.format());
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: mip,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size.width / 4 * block),
                    rows_per_image: Some(size.height / 4),
                },
                wgpu::Extent3d {
                    width: size.width,
                    height: size.height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    pub fn level(&self, mip: usize) -> Option<&[u8]> {
        self.levels.get(mip).map(Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codecs_follow_the_granted_features() {
        let all = wgpu::Features::TEXTURE_COMPRESSION_BC
            | wgpu::Features::TEXTURE_COMPRESSION_ASTC
            | wgpu::Features::TEXTURE_COMPRESSION_ETC2;
        assert_eq!(PageCodec::pick(all), Some(PageCodec::Bc7));
        assert_eq!(
            PageCodec::pick(all - wgpu::Features::TEXTURE_COMPRESSION_BC),
            Some(PageCodec::Astc)
        );
        assert_eq!(
            PageCodec::pick(wgpu::Features::TEXTURE_COMPRESSION_ETC2),
            Some(PageCodec::Etc2)
        );
        assert_eq!(PageCodec::pick(wgpu::Features::empty()), None);
    }

    #[test]
    fn compressed_pages_are_a_quarter_or_an_eighth_of_rgba() -> Result<(), StreamError> {
        let geometry = PageGeometry::new(900, 4, 3)?;
        assert_eq!(PageCodec::Bc7.page_bytes(geometry), 1_084_384);
        assert_eq!(PageCodec::Astc.page_bytes(geometry), 1_084_384);
        assert_eq!(PageCodec::Etc2.page_bytes(geometry), 542_192);
        Ok(())
    }

    #[test]
    fn a_page_of_the_wrong_codec_fails_loudly() -> Result<(), StreamError> {
        let geometry = PageGeometry::new(900, 4, 3)?;
        let mut decoder = PageDecoder::default();
        let error = decoder.decode("nothing.ktx2", &[0; 16], PageCodec::Bc7, geometry);
        assert!(matches!(error, Err(StreamError::Page { .. })));
        Ok(())
    }
}
