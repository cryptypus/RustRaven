use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ProcessKey, Severity, Timestamp, UnknownVariant};

macro_rules! event_kinds {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        /// What an event describes, independent of which provider reported it.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
        #[ts(export)]
        pub enum EventKind {
            $(#[serde(rename = $name)] $variant),+
        }

        impl EventKind {
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
        }

        impl FromStr for EventKind {
            type Err = UnknownVariant;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value {
                    $($name => Ok(Self::$variant),)+
                    _ => Err(UnknownVariant { kind: "event kind", value: value.to_owned() }),
                }
            }
        }
    };
}

event_kinds! {
    ProcessCreated => "process_created",
    ProcessTerminated => "process_terminated",
    ImageLoaded => "image_loaded",
    FileChanged => "file_changed",
    NetworkConnection => "network_connection",
    DnsQuery => "dns_query",
    RegistryChanged => "registry_changed",
    ServiceChanged => "service_changed",
    // A log entry with no more specific interpretation.
    LogRecord => "log_record",
}

impl fmt::Display for EventKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where an event came from, as named by Windows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct EventSource {
    /// Collector that delivered the event, such as `eventlog` or `etw`.
    pub collector: String,
    /// Windows provider name, such as `Microsoft-Windows-Kernel-Process`.
    pub provider: String,
    /// Event ID assigned by the provider.
    pub event_id: u32,
}

/// An event ready to be stored.
#[derive(Debug, Clone, PartialEq)]
pub struct NewEvent {
    pub kind: EventKind,
    pub severity: Severity,
    pub source: EventSource,
    pub occurred_at: Timestamp,
    pub process: Option<ProcessKey>,
    pub summary: String,
    /// RustRaven's interpretation of the record.
    pub normalized: serde_json::Value,
    /// The record as the provider delivered it, when available.
    pub raw: Option<String>,
    /// Stable identity. Storing the same key twice is a no-op, which lets a collector
    /// resume without importing records again, and two collectors report the same thing
    /// once. Keys share one space, so they start with what they identify, such as
    /// `log:System:4711` or `process-start:4820:134120736123456789`.
    pub dedup_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct StoredEvent {
    #[ts(type = "number")]
    pub id: i64,
    pub kind: EventKind,
    pub severity: Severity,
    pub source: EventSource,
    pub occurred_at: Timestamp,
    pub recorded_at: Timestamp,
    pub process: Option<ProcessKey>,
    pub summary: String,
    #[ts(type = "unknown")]
    pub normalized: serde_json::Value,
    pub raw: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_text_matches_its_json_form() {
        for kind in EventKind::ALL {
            assert_eq!(kind.as_str().parse(), Ok(*kind));
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
        }
        assert!("process-created".parse::<EventKind>().is_err());
    }
}
