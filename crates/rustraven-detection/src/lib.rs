//! Rule language and evaluation.
//!
//! A rule is a YAML file that says which events are worth a person's attention, and why.
//! It cannot contain code. [`Detector`] runs rules over events and returns [`Finding`]s,
//! which name the conditions, values and events that led to them. A finding is a reason
//! to look, never a verdict.
//!
//! The language:
//!
//! - `source` and `conditions` select events. Every matching event is a finding, unless
//!   there is a `count`.
//! - `count` needs `at_least` events `within` a time, per value of `group_by`, or with that
//!   many different values of `distinct`. It then stays silent for one more window.
//! - `sequence` needs its steps in order `within` a time, connected `by` a field or
//!   `by_process`: `same`, or `child` for a process started by that of the step before.
//! - A condition on a field the event does not have is false, except `exists: false`. So
//!   `not` around it is true. Add `exists` where that matters.
//! - The text operators other than `equals` and `not_equals` accept a list, of which one
//!   has to match.
//!
//! `schemas/rule.schema.json` describes the same format for editors.

mod builtin;
mod condition;
mod detector;
mod diagnostic;
mod lru;
mod network;
mod read;
mod read_logic;
mod reader;
mod rule;
mod state;
mod text;
mod yaml;

use std::collections::BTreeMap;

use rustraven_core::{EntityRef, Severity, Timestamp};
use rustraven_correlation::Signal;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use builtin::{BUILTIN, builtin_rules};
pub use condition::{EVENT_FIELDS, OPERATORS};
pub use detector::{Detector, evaluate};
pub use diagnostic::{Diagnostic, DiagnosticSeverity};
pub use rule::{Rule, RuleInfo, RuleKind, SCHEMA, check, check_against};

/// Something a rule considers worth a look, with everything that led to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Finding {
    pub rule_id: String,
    pub rule_name: String,
    pub rule_version: u32,
    pub severity: Severity,
    pub confidence: u8,
    /// Time of the last event involved.
    pub occurred_at: Timestamp,
    pub summary: String,
    pub matched: Vec<MatchedCondition>,
    /// For a count, the events that reached the threshold. Later ones in the same window
    /// are not added.
    #[ts(type = "number[]")]
    pub event_ids: Vec<i64>,
    pub entities: Vec<EntityRef>,
    pub evidence: BTreeMap<String, String>,
    pub severity_reason: String,
    pub false_positives: String,
}

/// A condition of the rule and the value it saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MatchedCondition {
    pub field: String,
    /// As in the rule, with `not` in front when the rule negates it. A count adds one with
    /// the operator `at_least`.
    pub operator: String,
    pub expected: String,
    pub actual: String,
    #[ts(type = "number")]
    pub event_id: i64,
}

impl Finding {
    /// The finding as input for [`rustraven_correlation::group`].
    pub fn signal(&self, id: i64) -> Signal {
        Signal {
            id,
            at: self.occurred_at,
            severity: self.severity,
            title: self.summary.clone(),
            entities: self.entities.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
