#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataUri {
    pub mime: Option<String>,
    pub bytes: Vec<u8>,
}

pub fn is_data_uri(uri: &str) -> bool {
    uri.starts_with("data:")
}

pub fn decode_data_uri(uri: &str) -> Result<DataUri, &'static str> {
    let body = uri
        .strip_prefix("data:")
        .ok_or("missing the data: scheme")?;
    let (header, payload) = body
        .split_once(',')
        .ok_or("missing the comma before the payload")?;
    let header = header
        .strip_suffix(";base64")
        .ok_or("only base64 payloads are supported")?;
    let mime = header
        .split(';')
        .next()
        .filter(|mime| !mime.is_empty())
        .map(str::to_owned);
    Ok(DataUri {
        mime,
        bytes: decode_base64(payload)?,
    })
}

fn sextet(byte: u8) -> Result<u32, &'static str> {
    Ok(u32::from(match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' | b'-' => 62,
        b'/' | b'_' => 63,
        _ => return Err("invalid base64 character"),
    }))
}

pub fn decode_base64(text: &str) -> Result<Vec<u8>, &'static str> {
    let digits = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(digits.len() * 3 / 4);
    for chunk in digits.chunks(4) {
        if chunk.len() == 1 {
            return Err("truncated base64 payload");
        }
        let mut word = 0_u32;
        for (position, &byte) in chunk.iter().enumerate() {
            word |= sextet(byte)? << (18 - 6 * position);
        }
        let [_, a, b, c] = word.to_be_bytes();
        out.extend_from_slice(&[a, b, c][..chunk.len() - 1]);
    }
    Ok(out)
}

pub fn resolve(base: &str, uri: &str) -> String {
    let uri = percent_decode(uri);
    match base.rfind('/') {
        Some(slash) => format!("{}/{uri}", &base[..slash]),
        None => uri,
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| bytes.get(index + 1..index + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(byte) = escaped {
            out.push(byte);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_payloads_decode_with_and_without_padding() {
        assert_eq!(decode_base64("TWFu").unwrap(), b"Man");
        assert_eq!(decode_base64("TWE=").unwrap(), b"Ma");
        assert_eq!(decode_base64("TQ==").unwrap(), b"M");
        assert_eq!(decode_base64("AAECAwQ").unwrap(), [0, 1, 2, 3, 4]);
        assert_eq!(decode_base64("T"), Err("truncated base64 payload"));
        assert_eq!(decode_base64("T*=="), Err("invalid base64 character"));
    }

    #[test]
    fn data_uris_carry_their_mime_type() {
        let uri = decode_data_uri("data:image/png;base64,TWFu").unwrap();
        assert_eq!(uri.mime.as_deref(), Some("image/png"));
        assert_eq!(uri.bytes, b"Man");
        let buffer = decode_data_uri("data:application/octet-stream;base64,AAEC").unwrap();
        assert_eq!(buffer.bytes, [0, 1, 2]);
        assert_eq!(
            decode_data_uri("data:text/plain,hi"),
            Err("only base64 payloads are supported")
        );
    }

    #[test]
    fn relative_uris_resolve_beside_the_document() {
        assert_eq!(
            resolve("models/box/box.gltf", "box%20data.bin"),
            "models/box/box data.bin"
        );
        assert_eq!(resolve("box.gltf", "textures/a.png"), "textures/a.png");
    }
}
