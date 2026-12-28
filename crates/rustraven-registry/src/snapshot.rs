use std::collections::VecDeque;

use rustraven_core::Timestamp;
use rustraven_platform::{RawValue, RegistryError as ReadError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::{RegistryError, location::Location};

const MAX_KEYS: usize = 10_000;
const MAX_VALUES: usize = 50_000;
/// Data beyond this size is not read.
const MAX_VALUE_BYTES: usize = 1024 * 1024;
const MAX_TEXT_CHARS: usize = 1024;

/// A key with its subkeys, as they were at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "RegistrySnapshot")]
pub struct Snapshot {
    pub key: String,
    pub taken_at: Timestamp,
    /// Includes the separate copy for 32-bit programs, under its own name.
    pub keys: Vec<KeySnapshot>,
    /// There was more than RustRaven reads at once.
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "RegistryKeySnapshot")]
pub struct KeySnapshot {
    /// Complete, starting with the hive's full name.
    pub key: String,
    pub values: Vec<ValueSnapshot>,
    /// Why the key could not be read.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "RegistryValueSnapshot")]
pub struct ValueSnapshot {
    /// Empty for the key's default value.
    pub name: String,
    /// Such as `REG_SZ`.
    pub kind: String,
    /// Text and numbers as such, anything else in hexadecimal.
    pub text: String,
    #[ts(type = "number")]
    pub size_bytes: u64,
    /// `text` is not the complete value.
    pub truncated: bool,
    /// SHA-256 of the complete data, if `text` is not complete. `None` for values that are
    /// too large to read.
    pub sha256: Option<String>,
}

/// Reads a key such as `HKLM\SOFTWARE\Example` with everything below it.
pub fn snapshot(key: &str) -> Result<Snapshot, RegistryError> {
    let locations = Location::parse(key)?.with_32_bit_copy();
    let snapshot = read(&locations);
    match locations[0].open() {
        Err(source) if snapshot.keys.iter().all(|k| k.problem.is_some()) => {
            Err(RegistryError::Unreadable {
                key: locations[0].shown(),
                source,
            })
        }
        _ => Ok(snapshot),
    }
}

/// Keys that do not exist are left out.
pub(crate) fn read(locations: &[Location]) -> Snapshot {
    let mut result = Snapshot {
        key: locations.first().map(Location::shown).unwrap_or_default(),
        taken_at: Timestamp::now(),
        keys: Vec::new(),
        truncated: false,
    };
    let mut values = 0;
    let mut waiting: VecDeque<Location> = locations.iter().cloned().collect();
    while let Some(location) = waiting.pop_front() {
        if result.keys.len() == MAX_KEYS || values >= MAX_VALUES {
            result.truncated = true;
            break;
        }
        let read = read_key(&location, MAX_VALUES - values);
        let (found, subkeys, more, problem) = match read {
            Ok((found, subkeys, more)) => (found, subkeys, more, None),
            // Deleted since its parent was read.
            Err(ReadError::Missing) => continue,
            Err(error) => (Vec::new(), Vec::new(), false, Some(error.to_string())),
        };
        values += found.len();
        result.truncated |= more;
        waiting.extend(subkeys.iter().map(|name| location.child(name)));
        result.keys.push(KeySnapshot {
            key: location.shown(),
            values: found,
            problem,
        });
    }
    result
}

type KeyContent = (Vec<ValueSnapshot>, Vec<String>, bool);

fn read_key(location: &Location, max_values: usize) -> Result<KeyContent, ReadError> {
    let key = location.open()?;
    let (values, more_values) = key.values(max_values, MAX_VALUE_BYTES)?;
    let (subkeys, more_keys) = key.subkeys(MAX_KEYS)?;
    let values = values.into_iter().map(render).collect();
    Ok((values, subkeys, more_values || more_keys))
}

fn render(value: RawValue) -> ValueSnapshot {
    let kind = kind_name(value.kind);
    let complete = value.data.as_deref().map(|data| text(value.kind, data));
    let short: String = complete
        .iter()
        .flat_map(|t| t.chars())
        .take(MAX_TEXT_CHARS)
        .collect();
    let truncated = complete.is_none_or(|complete| complete.len() > short.len());
    ValueSnapshot {
        name: value.name.replace('\0', "\u{2400}"),
        kind,
        text: short,
        size_bytes: value.size as u64,
        truncated,
        sha256: value
            .data
            .filter(|_| truncated)
            .map(|data| hex(&Sha256::digest(data))),
    }
}

fn kind_name(kind: u32) -> String {
    match kind {
        0 => "REG_NONE",
        1 => "REG_SZ",
        2 => "REG_EXPAND_SZ",
        3 => "REG_BINARY",
        4 => "REG_DWORD",
        5 => "REG_DWORD_BIG_ENDIAN",
        6 => "REG_LINK",
        7 => "REG_MULTI_SZ",
        11 => "REG_QWORD",
        other => return format!("type {other}"),
    }
    .to_owned()
}

/// Data that does not fit its type is shown in hexadecimal.
fn text(kind: u32, data: &[u8]) -> String {
    let (pairs, odd) = data.as_chunks::<2>();
    let string = || {
        let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        String::from_utf16_lossy(&units)
    };
    match (kind, data) {
        (1 | 2 | 6, _) if odd.is_empty() => {
            string().trim_end_matches('\0').replace('\0', "\u{2400}")
        }
        (7, _) if odd.is_empty() => string().trim_end_matches('\0').replace('\0', "; "),
        (4, &[a, b, c, d]) => u32::from_le_bytes([a, b, c, d]).to_string(),
        (5, &[a, b, c, d]) => u32::from_be_bytes([a, b, c, d]).to_string(),
        (11, _) => match <[u8; 8]>::try_from(data) {
            Ok(bytes) => u64::from_le_bytes(bytes).to_string(),
            Err(_) => hex(data),
        },
        _ => hex(data),
    }
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(kind: u32, data: &[u8]) -> ValueSnapshot {
        render(RawValue {
            name: "v".to_owned(),
            kind,
            size: data.len(),
            data: Some(data.to_vec()),
        })
    }

    #[test]
    fn values_are_shown_by_their_type() {
        assert_eq!(raw(1, b"a\0b\0\0\0").text, "ab");
        assert_eq!(raw(7, b"a\0\0\0b\0\0\0\0\0").text, "a; b");
        assert_eq!(raw(4, &[1, 1, 0, 0]).text, "257");
        assert_eq!(raw(4, &[1, 1]).text, "0101");
        assert_eq!(raw(3, &[0xAB, 1]).text, "ab01");
        let long = raw(3, &[7; 4000]);
        assert_eq!((long.text.len(), long.size_bytes), (MAX_TEXT_CHARS, 4000));
        assert!(long.truncated && long.sha256.is_some());
        assert_ne!(long.sha256, raw(3, &[8; 4000]).sha256);
    }

    #[test]
    fn missing_keys_are_an_error() {
        assert!(matches!(
            snapshot(r"HKCU\Software\RustRaven-No-Such-Key"),
            Err(RegistryError::Unreadable {
                source: ReadError::Missing,
                ..
            })
        ));
    }
}
