//! One request with its response.

use rustraven_core::Timestamp;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::MessageKind;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export, rename = "HttpHeader")]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "HttpMessage")]
pub struct Message {
    pub headers: Vec<Header>,
    /// As transferred, which may be compressed.
    #[ts(type = "number")]
    pub body_bytes: u64,
    /// The body was too large to keep all of it. It was still passed on completely.
    pub body_cut: bool,
}

impl Message {
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))?;
        Some(&found.value)
    }
}

/// Microseconds each part took. `None` if it did not happen, such as connecting when a
/// connection was used again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "HttpTiming")]
pub struct Timing {
    #[ts(type = "number | null")]
    pub connect: Option<u64>,
    #[ts(type = "number | null")]
    pub tls: Option<u64>,
    /// From sending the request to the first part of the answer.
    #[ts(type = "number | null")]
    pub wait: Option<u64>,
    #[ts(type = "number | null")]
    pub receive: Option<u64>,
    #[ts(type = "number | null")]
    pub total: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum ExchangeState {
    Active,
    /// A breakpoint holds the request until the user decides.
    RequestPaused,
    ResponsePaused,
    Done,
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Highlight {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Exchange {
    pub id: u32,
    pub started_at: Timestamp,
    /// The program that sent the request.
    pub process: Option<String>,
    /// An encrypted connection that was passed on unread. Only its host and size are known.
    pub tunnel: bool,
    pub method: String,
    pub url: String,
    pub host: String,
    /// With the query.
    pub path: String,
    pub request: Message,
    pub status: Option<u16>,
    pub response: Option<Message>,
    pub state: ExchangeState,
    pub timing: Timing,
    pub highlight: Option<Highlight>,
    pub hidden: bool,
    /// What else is worth knowing, in words.
    pub changes: Vec<String>,
    /// What rules and the user did to it, in order. Missing in sessions from before this
    /// was recorded.
    #[serde(default)]
    pub effects: Vec<Effect>,
}

/// One thing that a rule or the user did to an exchange.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "HttpEffect")]
pub struct Effect {
    /// `None` for what the user did at a breakpoint.
    pub rule: Option<String>,
    /// In words, such as "replaced text in the body".
    pub text: String,
    /// What was changed, if something was.
    pub part: Option<ChangedPart>,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "part", rename_all = "snake_case")]
#[ts(export, rename = "HttpChangedPart")]
pub enum ChangedPart {
    Address,
    Status,
    Header { message: MessageKind, name: String },
    Body { message: MessageKind },
}

impl Effect {
    /// Something that changed nothing in the messages.
    pub(crate) fn note(rule: &str, text: impl Into<String>) -> Self {
        Self {
            rule: Some(rule.to_owned()),
            text: text.into(),
            part: None,
            before: None,
            after: None,
        }
    }

    pub(crate) fn change(
        rule: Option<&str>,
        text: &str,
        part: ChangedPart,
        before: Option<String>,
        after: Option<String>,
    ) -> Self {
        Self {
            rule: rule.map(str::to_owned),
            text: text.to_owned(),
            part: Some(part),
            before,
            after,
        }
    }
}

impl Exchange {
    pub fn is_finished(&self) -> bool {
        matches!(
            self.state,
            ExchangeState::Done | ExchangeState::Failed { .. }
        )
    }
}
