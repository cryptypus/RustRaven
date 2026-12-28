//! Requests about events, alerts, relationships and investigations.

use rustraven_core::{EntityRef, ProcessKey, StoredEvent};
use rustraven_correlation::Subgraph;
use rustraven_platform::Connection;
use rustraven_storage::{
    Alert, AlertFilter, AlertStatus, EventCursor, EventFilter, Investigation, InvestigationStatus,
    ProcessRecord,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ActivityRequest {
    pub since: rustraven_core::Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct EventsRequest {
    pub filter: EventFilter,
    pub after: Option<EventCursor>,
    pub limit: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct IdRequest {
    #[ts(type = "number")]
    pub id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct AlertsRequest {
    pub filter: AlertFilter,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct AlertStatusRequest {
    #[ts(type = "number")]
    pub id: i64,
    pub status: AlertStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AlertDetail {
    pub alert: Alert,
    /// What the alert is based on, oldest first.
    pub events: Vec<StoredEvent>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IncidentView {
    pub reason: String,
    /// Oldest first.
    pub alerts: Vec<Alert>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProcessHistory {
    /// `None` when the process was never recorded.
    pub record: Option<ProcessRecord>,
    /// Including those that have ended, oldest first.
    pub children: Vec<ProcessRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct GraphRequest {
    pub entity: EntityRef,
    /// How many steps to follow, at most 4.
    pub depth: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InvestigationDetail {
    pub investigation: Investigation,
    /// Relationships that follow from the evidence.
    pub graph: Subgraph,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct NewInvestigation {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InvestigationId {
    #[ts(type = "number")]
    pub id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct InvestigationChange {
    #[ts(type = "number")]
    pub id: i64,
    pub name: String,
    pub description: String,
    pub status: InvestigationStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct EvidenceRequest {
    #[ts(type = "number")]
    pub investigation: i64,
    pub source: EvidenceSource,
}

/// Names what to add. RustRaven reads the content itself, so that the interface cannot
/// supply made-up evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export)]
pub enum EvidenceSource {
    Event {
        #[ts(type = "number")]
        id: i64,
    },
    Alert {
        #[ts(type = "number")]
        id: i64,
    },
    Process {
        key: ProcessKey,
    },
    File {
        path: String,
    },
    /// Must still be open.
    Connection {
        connection: Connection,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct NoteRequest {
    #[ts(type = "number")]
    pub investigation: i64,
    /// `None` adds a note.
    #[ts(type = "number | null")]
    pub note: Option<i64>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct InvestigationExport {
    #[ts(type = "number")]
    pub id: i64,
    /// Existing folder in which a new one is created.
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ExportResult {
    /// The new folder.
    pub folder: String,
    pub files: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VerifyResult {
    pub intact: bool,
    /// One line for each file that is missing, changed or not listed.
    pub problems: Vec<String>,
}
