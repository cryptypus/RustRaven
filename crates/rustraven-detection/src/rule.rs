use rustraven_core::{EventKind, Severity};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{Diagnostic, condition::Condition, diagnostic::closest, read};

/// The version of the rule language this build reads.
pub const SCHEMA: u32 = 1;

/// A checked rule. It keeps the text it was read from, so exporting it gives back exactly
/// what the author wrote, comments included.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: u32,
    pub severity: Severity,
    pub severity_reason: String,
    pub confidence: u8,
    /// [`Detector`](crate::Detector) skips the rule when this is `false`. Changing it does
    /// not change the exported text.
    pub enabled: bool,
    pub tags: Vec<String>,
    pub references: Vec<String>,
    pub false_positives: String,
    pub(crate) evidence: Vec<String>,
    pub(crate) logic: Logic,
    pub(crate) text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Logic {
    /// Every matching event is a finding.
    Event(Step),
    Count(Step, Count),
    Sequence(Sequence),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Step {
    pub kinds: Vec<EventKind>,
    pub condition: Option<Condition>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Count {
    pub at_least: usize,
    pub within: Span,
    pub group_by: Option<String>,
    pub distinct: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sequence {
    pub steps: Vec<Step>,
    pub within: Span,
    pub join: Join,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Join {
    Field(String),
    /// All steps are about one process.
    SameProcess,
    /// Each step is about a process started by the process of the step before.
    ChildProcess,
}

/// A length of time, with the text it was written as.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Span {
    pub micros: i64,
    pub text: String,
}

/// What a list of rules shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuleInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: u32,
    pub severity: Severity,
    pub severity_reason: String,
    pub confidence: u8,
    pub enabled: bool,
    pub tags: Vec<String>,
    pub references: Vec<String>,
    pub false_positives: String,
    pub sources: Vec<EventKind>,
    pub kind: RuleKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RuleKind {
    Event,
    Count,
    Sequence,
}

impl Rule {
    /// Reads a rule. Fails with every problem found, not just the first. Warnings alone do
    /// not fail; [`check`] returns them.
    pub fn parse(yaml: &str) -> Result<Self, Vec<Diagnostic>> {
        let (rule, diagnostics) = read::read(yaml);
        rule.ok_or(diagnostics)
    }

    /// The rule as it was written.
    pub fn export(&self) -> &str {
        &self.text
    }

    /// Event kinds the rule looks at, each once.
    pub fn sources(&self) -> Vec<EventKind> {
        let mut kinds = Vec::new();
        for kind in self.steps().iter().flat_map(|step| &step.kinds) {
            if !kinds.contains(kind) {
                kinds.push(*kind);
            }
        }
        kinds
    }

    pub fn info(&self) -> RuleInfo {
        RuleInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            version: self.version,
            severity: self.severity,
            severity_reason: self.severity_reason.clone(),
            confidence: self.confidence,
            enabled: self.enabled,
            tags: self.tags.clone(),
            references: self.references.clone(),
            false_positives: self.false_positives.clone(),
            sources: self.sources(),
            kind: match self.logic {
                Logic::Event(_) => RuleKind::Event,
                Logic::Count(..) => RuleKind::Count,
                Logic::Sequence(_) => RuleKind::Sequence,
            },
        }
    }

    pub(crate) fn steps(&self) -> &[Step] {
        match &self.logic {
            Logic::Event(step) | Logic::Count(step, _) => std::slice::from_ref(step),
            Logic::Sequence(sequence) => &sequence.steps,
        }
    }
}

/// Every problem in the rule, in order of place.
pub fn check(yaml: &str) -> Vec<Diagnostic> {
    read::read(yaml).1
}

/// Like [`check`], and also reports when the ID belongs to another rule.
pub fn check_against(yaml: &str, other_ids: &[&str]) -> Vec<Diagnostic> {
    let mut diagnostics = check(yaml);
    if let Some((id, at)) = read::id(yaml)
        && other_ids.contains(&id.as_str())
    {
        let message = format!("Another rule already has the ID `{id}`. IDs must be unique.");
        diagnostics.push(Diagnostic::error(at, message));
        diagnostics.sort_by_key(|d| (d.line, d.column));
    }
    diagnostics
}

/// ` Did you mean …?` or nothing.
pub(crate) fn suggestion<'a>(text: &str, known: impl IntoIterator<Item = &'a str>) -> String {
    closest(text, known).map_or_else(String::new, |word| format!(" Did you mean `{word}`?"))
}
