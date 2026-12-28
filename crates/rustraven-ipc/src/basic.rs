//! Requests about the computer, its processes and files, search, the console and
//! workspaces.

use rustraven_core::{Config, LogLevel, ProcessKey, StoredEvent, Timestamp};
use rustraven_platform::{Capability, Connection, HostInfo};
use rustraven_process::ProcessInfo;
use rustraven_storage::{Alert, DatabaseStats, WriterStats};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct SearchRequest {
    /// Words and `field:value` filters, all of which must match.
    pub query: String,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SearchResults {
    pub processes: Vec<ProcessInfo>,
    /// Matches found, including those beyond the limit.
    pub total_processes: u32,
    pub connections: Vec<FoundConnection>,
    pub total_connections: u32,
    /// Latest first. How many more there are is not counted.
    pub events: Vec<StoredEvent>,
    pub alerts: Vec<Alert>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FoundConnection {
    pub connection: Connection,
    /// `None` for closed connections that Windows still lists, and when the process ended
    /// while the search ran.
    pub process: Option<ProcessInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ConnectionsRequest {
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct RestartRequest {
    pub elevated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct FileRequest {
    /// Complete path on a drive or network share.
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ConsoleRequest {
    pub line: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ConsoleOutput {
    pub text: String,
    /// `false` when the command failed; `text` then explains why.
    pub success: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct LogsRequest {
    /// Return only lines after this sequence number. `0` returns all kept lines.
    #[ts(type = "number")]
    pub after: u64,
}

/// One line of RustRaven's own log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LogLine {
    /// Counts up from 1 since startup.
    #[ts(type = "number")]
    pub sequence: u64,
    pub at: Timestamp,
    pub level: LogLevel,
    /// The part of RustRaven that wrote the line.
    pub component: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct WorkspaceOpen {
    /// `None` opens the most recently used workspace.
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct WorkspaceRename {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct NameRequest {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct SwitchRequest {
    pub id: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct FolderRequest {
    /// Complete path of an existing folder.
    pub folder: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ProcessRequest {
    pub key: ProcessKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct EndedRequest {
    /// Part of a name or path. Empty for all.
    pub text: String,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct RegistryRequest {
    /// Starts with `HKLM\\` or `HKCU\\`.
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SystemStatus {
    pub version: String,
    pub started_at: Timestamp,
    /// `None` when Windows could not be queried; `problems` says why.
    pub host: Option<HostInfo>,
    /// `None` when the privilege level could not be determined.
    pub elevated: Option<bool>,
    pub capabilities: Vec<Capability>,
    pub database: DatabaseStats,
    pub writer: WriterStats,
    pub log_folder: String,
    pub problems: Vec<Problem>,
    /// Alerts nobody has looked at.
    #[ts(type = "number")]
    pub new_alerts: i64,
}

/// Something that is wrong now and that the user can see or act on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Problem {
    pub source: ProblemSource,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ProblemSource {
    Configuration,
    Detection,
    Logging,
    Platform,
    Retention,
    Storage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ConfigView {
    pub config: Config,
    pub path: String,
    /// Set when the file could not be loaded. `config` then holds the defaults.
    pub problem: Option<String>,
}
