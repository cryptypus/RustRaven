use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 100 ns intervals between 1601-01-01 (FILETIME epoch) and 1970-01-01 (Unix epoch).
const FILETIME_UNIX_OFFSET: i128 = 116_444_736_000_000_000;

/// UTC time in microseconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, type = "number")]
pub struct Timestamp(i64);

impl Timestamp {
    pub const fn from_micros(micros: i64) -> Self {
        Self(micros)
    }

    pub const fn as_micros(self) -> i64 {
        self.0
    }

    pub fn now() -> Self {
        Self::from(SystemTime::now())
    }

    /// Converts a Windows `FILETIME`. Precision below one microsecond is truncated.
    pub fn from_filetime(filetime: u64) -> Self {
        let micros = (i128::from(filetime) - FILETIME_UNIX_OFFSET).div_euclid(10);
        // u64::MAX / 10 is below i64::MAX, so the cast cannot truncate.
        Self(micros as i64)
    }

    pub fn saturating_sub(self, duration: Duration) -> Self {
        let micros = i64::try_from(duration.as_micros()).unwrap_or(i64::MAX);
        Self(self.0.saturating_sub(micros))
    }
}

impl From<SystemTime> for Timestamp {
    fn from(value: SystemTime) -> Self {
        let clamp = |d: Duration| i64::try_from(d.as_micros()).unwrap_or(i64::MAX);
        match value.duration_since(UNIX_EPOCH) {
            Ok(after) => Self(clamp(after)),
            Err(before) => Self(-clamp(before.duration())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filetime_epochs_convert_exactly() {
        assert_eq!(
            Timestamp::from_filetime(116_444_736_000_000_000).as_micros(),
            0
        );
        assert_eq!(
            Timestamp::from_filetime(0).as_micros(),
            -11_644_473_600_000_000
        );
    }

    #[test]
    fn filetime_truncates_towards_the_past() {
        assert_eq!(
            Timestamp::from_filetime(116_444_736_000_000_019).as_micros(),
            1
        );
        assert_eq!(
            Timestamp::from_filetime(116_444_735_999_999_999).as_micros(),
            -1
        );
    }

    #[test]
    fn largest_filetime_does_not_overflow() {
        assert!(Timestamp::from_filetime(u64::MAX).as_micros() > 0);
    }

    #[test]
    fn system_time_before_1970_is_negative() {
        let time = UNIX_EPOCH - Duration::from_micros(5);
        assert_eq!(Timestamp::from(time).as_micros(), -5);
    }
}
