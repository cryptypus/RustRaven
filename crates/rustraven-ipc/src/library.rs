//! Requests about rules, indicator lists and extensions.

use rustraven_core::{Severity, Timestamp};
use rustraven_detection::Finding;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "from", rename_all = "snake_case")]
#[ts(export)]
pub enum RuleOrigin {
    BuiltIn,
    /// Built in, but changed by the user.
    Changed,
    User,
    Extension {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuleSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub severity: Severity,
    pub confidence: u8,
    pub enabled: bool,
    pub origin: RuleOrigin,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuleDetail {
    pub info: RuleSummary,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct RuleRequest {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct RuleSource {
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct RuleTest {
    pub source: String,
    /// Evaluate stored events from this time on.
    pub since: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuleTestResult {
    pub findings: Vec<Finding>,
    pub events: u32,
    /// There were more events than a test reads. The latest ones were used.
    pub limited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ImportResult {
    pub imported: Vec<String>,
    /// One line for each rule that was not imported.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IndicatorListInfo {
    pub name: String,
    /// Where it was downloaded from, if it was.
    pub address: Option<String>,
    pub received_at: Timestamp,
    pub indicators: u32,
    /// Entries that were left out, with the reason.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct DownloadRequest {
    /// Must be https.
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ExtensionInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    /// What it adds, such as "12 detection rules".
    pub provides: Vec<String>,
    pub state: ExtensionState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum ExtensionState {
    /// Waiting for the user to allow it.
    New,
    /// Allowed before, but its content is different now.
    Changed,
    Allowed,
    /// Cannot be used.
    Refused {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ApproveRequest {
    pub id: String,
    pub allow: bool,
}
