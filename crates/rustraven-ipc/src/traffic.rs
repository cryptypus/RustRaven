//! Requests of the traffic inspector. Its two halves share nothing but this file.

use rustraven_traffic::http::{BreakpointAnswer, HttpRule, MessageKind};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct TrafficSessionRequest {
    #[ts(type = "number")]
    pub session: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct TrafficItemRequest {
    #[ts(type = "number")]
    pub session: i64,
    pub id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct TrafficListRequest {
    #[ts(type = "number")]
    pub session: i64,
    pub filter: String,
    /// The version or packet number that the previous page ended with, zero to begin.
    #[ts(type = "number")]
    pub after: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct TrafficExportRequest {
    #[ts(type = "number")]
    pub session: i64,
    pub filter: String,
    /// The file is created there and never replaces another one.
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct HttpExportRequest {
    #[ts(type = "number")]
    pub session: i64,
    pub filter: String,
    /// Only these, whatever the filter says.
    pub ids: Option<Vec<u32>>,
    /// The file is created there and never replaces another one.
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct HttpDeleteRequest {
    #[ts(type = "number")]
    pub session: i64,
    pub ids: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct HttpAnswerRequest {
    pub id: u32,
    pub answer: BreakpointAnswer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct HttpRulesRequest {
    pub rules: Vec<HttpRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PacketSource {
    pub id: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct PacketStartRequest {
    /// `None` for all network interfaces.
    pub source: Option<u32>,
    /// The capture ends by itself at this size.
    pub megabytes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct HttpHoldRequest {
    /// `None` holds nothing.
    pub message: Option<MessageKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct HttpTryRuleRequest {
    #[ts(type = "number")]
    pub session: i64,
    pub rule: HttpRule,
}
