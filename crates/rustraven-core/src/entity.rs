use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ProcessKey, Timestamp, fields};

/// Something an event can be about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum EntityKind {
    Process,
    File,
    Service,
    Address,
    Domain,
    RegistryKey,
    User,
    Event,
    Alert,
}

/// Names an entity. `kind` and `id` identify it; `label` is only for display.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct EntityRef {
    pub kind: EntityKind,
    /// Stable identity in a form that compares equal for the same thing. See the
    /// constructors.
    pub id: String,
    pub label: String,
}

impl EntityRef {
    /// `pid:creation-time`, or `pid:unknown` when the creation time is not known. The
    /// latter must not be treated as the same process as any other.
    pub fn process(key: ProcessKey, name: &str) -> Self {
        let created = key
            .created_filetime
            .map_or_else(|| "unknown".to_owned(), |t| t.to_string());
        Self {
            kind: EntityKind::Process,
            id: format!("{}:{created}", key.pid),
            label: name.to_owned(),
        }
    }

    /// Paths, registry keys, services, domains and users ignore case in Windows.
    pub fn named(kind: EntityKind, name: &str) -> Self {
        Self {
            kind,
            id: name.to_lowercase(),
            label: name.to_owned(),
        }
    }

    pub fn event(id: i64, label: &str) -> Self {
        Self {
            kind: EntityKind::Event,
            id: id.to_string(),
            label: label.to_owned(),
        }
    }
}

/// How a relationship is known.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(tag = "basis", rename_all = "snake_case")]
#[ts(export)]
pub enum Provenance {
    /// Reported by Windows in the named event.
    Observed {
        #[ts(type = "number")]
        event_id: i64,
    },
    /// Concluded by RustRaven. `reason` says from what.
    Inferred { reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RelationKind {
    /// A process started another process.
    Started,
    /// A process runs a file.
    RunsFrom,
    /// A process loaded a library.
    Loaded,
    /// A process or an unknown actor changed a file, registry key or service.
    Changed,
    ConnectedTo,
    Resolved,
    /// A service runs as a process or from a file.
    ServiceOf,
    /// A process runs as a user.
    RunsAs,
    /// An alert or event is about an entity.
    About,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Relation {
    pub from: EntityRef,
    pub to: EntityRef,
    pub kind: RelationKind,
    pub provenance: Provenance,
    pub at: Timestamp,
}

impl EntityKind {
    /// The same text as in JSON.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Process => "process",
            Self::File => "file",
            Self::Service => "service",
            Self::Address => "address",
            Self::Domain => "domain",
            Self::RegistryKey => "registry_key",
            Self::User => "user",
            Self::Event => "event",
            Self::Alert => "alert",
        }
    }
}

/// Everything an event names, without duplicates. Processes whose creation time is not
/// known are left out, because their PID could mean another process.
pub fn entities_of(process: Option<ProcessKey>, normalized: &serde_json::Value) -> Vec<EntityRef> {
    let text = |name: &str| {
        normalized
            .get(name)
            .and_then(|v| v.as_str())
            .filter(|t| !t.is_empty())
    };
    let mut entities = Vec::new();
    if let Some(key) = process.filter(|key| key.created_filetime.is_some()) {
        let name = text(fields::PROCESS_NAME).unwrap_or("unnamed process");
        entities.push(EntityRef::process(key, name));
    }
    let parent = normalized
        .get(fields::PARENT_PID)
        .and_then(serde_json::Value::as_u64)
        .and_then(|pid| u32::try_from(pid).ok())
        .zip(text(fields::PARENT_FILETIME).and_then(|t| t.parse().ok()));
    if let Some((pid, filetime)) = parent {
        let key = ProcessKey {
            pid,
            created_filetime: Some(filetime),
        };
        let name = text(fields::PARENT_NAME).unwrap_or("unnamed process");
        entities.push(EntityRef::process(key, name));
    }
    for (field, kind) in [
        (fields::PROCESS_PATH, EntityKind::File),
        (fields::FILE_PATH, EntityKind::File),
        (fields::REGISTRY_KEY, EntityKind::RegistryKey),
        (fields::SERVICE_NAME, EntityKind::Service),
        (fields::REMOTE_ADDRESS, EntityKind::Address),
        (fields::DNS_NAME, EntityKind::Domain),
        (fields::PROCESS_USER, EntityKind::User),
        (fields::USER_NAME, EntityKind::User),
    ] {
        entities.extend(text(field).map(|name| EntityRef::named(kind, name)));
    }
    let mut seen = std::collections::HashSet::new();
    entities.retain(|e| seen.insert((e.kind, e.id.clone())));
    entities
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_are_found_once_and_never_guessed() {
        let key = ProcessKey {
            pid: 7,
            created_filetime: Some(9),
        };
        let normalized = serde_json::json!({
            "process.name": "a.exe",
            "process.path": r"C:\A.exe",
            "file.path": r"c:\a.exe",
            "process.parent_pid": 3,
            "dns.name": "Example.test",
        });
        let found = entities_of(Some(key), &normalized);
        let ids: Vec<_> = found
            .iter()
            .map(|e| (e.kind.as_str(), e.id.as_str()))
            .collect();
        // The parent has no creation time, so it is not named.
        assert_eq!(
            ids,
            [
                ("process", "7:9"),
                ("file", r"c:\a.exe"),
                ("domain", "example.test")
            ]
        );
        let unknown = ProcessKey {
            pid: 7,
            created_filetime: None,
        };
        assert!(entities_of(Some(unknown), &serde_json::json!({})).is_empty());
    }

    #[test]
    fn kind_text_matches_its_json_form() {
        let all = [
            EntityKind::Process,
            EntityKind::RegistryKey,
            EntityKind::Address,
        ];
        for kind in all {
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
        }
    }
}
