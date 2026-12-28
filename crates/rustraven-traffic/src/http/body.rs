//! Bodies as people read them.

use std::io::{self, Read};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::Message;

/// A small body can unpack to a huge one, so unpacking ends here.
const LARGEST: u64 = 32 * 1024 * 1024;
const SHOWN_TEXT: usize = 2 * 1024 * 1024;
const SHOWN_BYTES: usize = 16 * 1024;
const IMAGES: &[&str] = &[
    "image/avif",
    "image/bmp",
    "image/gif",
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/x-icon",
    "image/vnd.microsoft.icon",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export)]
pub enum BodyContent {
    Empty,
    Text {
        text: String,
    },
    /// A picture that a browser can show, complete.
    Image {
        media_type: String,
        base64: String,
    },
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BodyView {
    pub content: BodyContent,
    /// The beginning of the unpacked body.
    pub bytes: Vec<u8>,
    /// What has to be known about it, such as that only the beginning is shown.
    pub notes: Vec<String>,
}

/// Undoes `Content-Encoding`. Data that ends early gives what could be read.
pub(crate) fn unpack(data: &[u8], encoding: &str) -> Result<(Vec<u8>, bool), String> {
    let mut data = data.to_vec();
    let mut complete = true;
    for encoding in encoding.split(',').rev() {
        let mut output = Vec::new();
        let mut read = |reader: &mut dyn Read| reader.take(LARGEST).read_to_end(&mut output);
        let result: io::Result<usize> = match encoding.trim().to_ascii_lowercase().as_str() {
            "" | "identity" => continue,
            "gzip" | "x-gzip" => read(&mut flate2::read::MultiGzDecoder::new(&*data)),
            // Some servers leave out the two bytes that the standard asks for.
            "deflate" if data.first().is_some_and(|b| b & 0xf == 8) => {
                read(&mut flate2::read::ZlibDecoder::new(&*data))
            }
            "deflate" => read(&mut flate2::read::DeflateDecoder::new(&*data)),
            "br" => read(&mut brotli_decompressor::Decompressor::new(&*data, 8_192)),
            "zstd" => ruzstd::decoding::StreamingDecoder::new(&*data)
                .map_err(io::Error::other)
                .and_then(|mut decoder| read(&mut decoder)),
            other => return Err(format!("Compressed as {other}, which cannot be read")),
        };
        complete &= result.is_ok() && (output.len() as u64) < LARGEST;
        if output.is_empty() && result.is_err() {
            return Err("The compressed content is damaged or incomplete".to_owned());
        }
        data = output;
    }
    Ok((data, complete))
}

pub(crate) fn view(message: &Message, data: &[u8]) -> BodyView {
    let mut notes = Vec::new();
    if message.body_cut {
        notes.push("Only the beginning was kept".to_owned());
    }
    let encoding = message.header("content-encoding").unwrap_or_default();
    let data = match unpack(data, encoding) {
        Ok((data, complete)) => {
            if !complete && !message.body_cut {
                notes.push("Could not be unpacked completely".to_owned());
            }
            data
        }
        Err(reason) => {
            notes.push(reason);
            data.to_vec()
        }
    };
    if data.is_empty() {
        return BodyView {
            content: BodyContent::Empty,
            bytes: Vec::new(),
            notes,
        };
    }
    let kind = message.header("content-type").unwrap_or_default();
    let shown = &data[..data.len().min(SHOWN_TEXT)];
    let text = match std::str::from_utf8(shown) {
        // Cutting may have split the last character.
        Ok(text) => Some(text.to_owned()),
        Err(error) if shown.len() - error.valid_up_to() < 4 && error.error_len().is_none() => {
            Some(String::from_utf8_lossy(&shown[..error.valid_up_to()]).into_owned())
        }
        Err(_) if kind.starts_with("text/") => Some(String::from_utf8_lossy(shown).into_owned()),
        Err(_) => None,
    }
    .filter(|text| !text.contains('\0'));
    let bytes = data[..data.len().min(SHOWN_BYTES)].to_vec();
    let media = kind.split(';').next().unwrap_or_default().trim();
    let (content, limit) = match text {
        Some(text) => (BodyContent::Text { text }, SHOWN_TEXT),
        // Vector images are text, and are shown as such.
        None if IMAGES.contains(&media) && notes.is_empty() => (
            BodyContent::Image {
                media_type: media.to_owned(),
                base64: STANDARD.encode(&data),
            },
            usize::MAX,
        ),
        None => (BodyContent::Binary, SHOWN_BYTES),
    };
    if data.len() > limit {
        notes.push(format!("Shows the first {} KB", limit / 1024));
    }
    BodyView {
        content,
        bytes,
        notes,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::Write;

    use super::{super::Header, *};

    fn message(headers: &[(&str, &str)]) -> Message {
        Message {
            headers: headers
                .iter()
                .map(|(name, value)| Header {
                    name: (*name).into(),
                    value: (*value).into(),
                })
                .collect(),
            ..Message::default()
        }
    }

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn compressed_text_is_readable() {
        let packed = gzip("grüße".as_bytes());
        let shown = view(&message(&[("Content-Encoding", "gzip")]), &packed);
        assert_eq!(
            shown.content,
            BodyContent::Text {
                text: "grüße".into()
            }
        );
        assert!(shown.notes.is_empty());
        let damaged = view(&message(&[("Content-Encoding", "gzip")]), b"nonsense");
        assert_eq!(damaged.notes.len(), 1);
        for encoding in ["br", "zstd", "deflate", "gzip, br", "made-up"] {
            // Whatever a server claims must not end in a panic.
            view(&message(&[("Content-Encoding", encoding)]), b"\x08nonsense");
        }
    }

    #[test]
    fn unpacking_has_a_limit() {
        let packed = gzip(&vec![0; LARGEST as usize + 1_000]);
        let (data, complete) = unpack(&packed, "gzip").unwrap();
        assert_eq!((data.len() as u64, complete), (LARGEST, false));
    }

    #[test]
    fn binary_content_is_not_shown_as_text() {
        let shown = view(&message(&[("Content-Type", "image/png")]), &[0x89, 0, 255]);
        assert!(matches!(shown.content, BodyContent::Image { .. }));
        let shown = view(&message(&[]), &[0x89, 0, 255]);
        assert_eq!(
            (shown.content, shown.bytes),
            (BodyContent::Binary, vec![0x89, 0, 255])
        );
        assert_eq!(view(&message(&[]), b"").content, BodyContent::Empty);
    }
}
