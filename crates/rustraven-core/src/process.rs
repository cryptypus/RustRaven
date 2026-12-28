use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Timestamp;

/// Identifies one process instance.
///
/// Windows reuses PIDs, so a PID alone can refer to different processes over time.
/// The creation time is the raw `FILETIME` so that equality is exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProcessKey {
    pub pid: u32,
    /// `None` when the source reported a PID without a creation time. Such a key
    /// cannot be proven to match any other observation of the same PID.
    #[serde(with = "filetime_string")]
    #[ts(type = "string | null")]
    pub created_filetime: Option<u64>,
}

impl ProcessKey {
    pub fn created_at(&self) -> Option<Timestamp> {
        self.created_filetime.map(Timestamp::from_filetime)
    }
}

/// `FILETIME` values exceed the integers JavaScript can represent exactly.
mod filetime_string {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(value: &Option<u64>, s: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(v) => s.collect_str(v),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
        Option::<String>::deserialize(d)?
            .map(|text| text.parse().map_err(D::Error::custom))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creation_time_survives_json_without_losing_precision() {
        let key = ProcessKey {
            pid: 4820,
            created_filetime: Some(134_120_736_123_456_789),
        };
        let json = serde_json::to_string(&key).unwrap();
        assert_eq!(
            json,
            r#"{"pid":4820,"created_filetime":"134120736123456789"}"#
        );
        assert_eq!(serde_json::from_str::<ProcessKey>(&json).unwrap(), key);
    }

    #[test]
    fn a_reused_pid_is_a_different_process() {
        let first = ProcessKey {
            pid: 100,
            created_filetime: Some(1),
        };
        let second = ProcessKey {
            pid: 100,
            created_filetime: Some(2),
        };
        assert_ne!(first, second);
    }
}
