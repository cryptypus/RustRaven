use std::borrow::Cow;

use rustraven_core::{Severity, StoredEvent};
use serde_json::{Number, Value};

use crate::{
    MatchedCondition,
    network::Network,
    text::{fold, glob, shorten},
};

/// Facts about the event itself, which rules use like any other field.
pub const EVENT_FIELDS: &[&str] = &[
    "event.id",
    "event.provider",
    "event.collector",
    "event.severity",
    "event.summary",
];

/// Values in findings are cut to this many characters.
pub(crate) const MAX_SHOWN: usize = 1024;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Condition {
    All(Vec<Condition>),
    Any(Vec<Condition>),
    Not(Box<Condition>),
    Field(FieldCondition),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FieldCondition {
    pub field: String,
    pub operator: Operator,
    /// The value as written in the rule.
    pub expected: String,
    pub case_sensitive: bool,
    pub test: Test,
}

macro_rules! operators {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum Operator { $($variant),+ }

        /// Every operator, for completing rules.
        pub const OPERATORS: &[&str] = &[$($name),+];

        impl Operator {
            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }

            pub fn parse(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)+ _ => None }
            }
        }
    };
}

operators! {
    Equals => "equals",
    NotEquals => "not_equals",
    Contains => "contains",
    StartsWith => "starts_with",
    EndsWith => "ends_with",
    In => "in",
    Matches => "matches",
    Greater => "greater",
    Less => "less",
    Exists => "exists",
    InNetwork => "in_network",
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Test {
    /// True if any of the values equals the actual one, or none when `negated`.
    Equals {
        values: Vec<Literal>,
        negated: bool,
    },
    /// These hold when any of the values does.
    Contains(Vec<String>),
    StartsWith(Vec<String>),
    EndsWith(Vec<String>),
    Matches(Vec<Vec<char>>),
    InNetwork(Vec<Network>),
    Greater(f64),
    Less(f64),
    Exists(bool),
}

/// Text to compare with, already folded unless case matters.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Literal {
    pub text: String,
    /// Set when written as a number, so that `5` equals `5.0` and `"5"`.
    pub number: Option<f64>,
}

enum Actual<'a> {
    Text(&'a str),
    Number(&'a Number),
    Integer(u32),
    Boolean(bool),
}

impl Actual<'_> {
    fn text(&self) -> Cow<'_, str> {
        match self {
            Self::Text(text) => Cow::Borrowed(text),
            Self::Number(number) => Cow::Owned(number.to_string()),
            Self::Integer(number) => Cow::Owned(number.to_string()),
            Self::Boolean(value) => Cow::Borrowed(if *value { "true" } else { "false" }),
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Self::Text(text) => text.trim().parse().ok(),
            Self::Number(number) => number.as_f64(),
            Self::Integer(number) => Some(f64::from(*number)),
            Self::Boolean(_) => None,
        }
    }
}

fn lookup<'a>(event: &'a StoredEvent, field: &str) -> Option<Actual<'a>> {
    if field.starts_with("event.") {
        return match field {
            "event.id" => Some(Actual::Integer(event.source.event_id)),
            "event.provider" => Some(Actual::Text(&event.source.provider)),
            "event.collector" => Some(Actual::Text(&event.source.collector)),
            "event.summary" => Some(Actual::Text(&event.summary)),
            "event.severity" => Some(Actual::Text(severity_name(event.severity))),
            _ => None,
        };
    }
    match event.normalized.get(field)? {
        Value::String(text) => Some(Actual::Text(text)),
        Value::Number(number) => Some(Actual::Number(number)),
        Value::Bool(value) => Some(Actual::Boolean(*value)),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

/// The value of a field as text, if the event has it.
pub(crate) fn field_text<'a>(event: &'a StoredEvent, field: &str) -> Option<Cow<'a, str>> {
    match lookup(event, field)? {
        Actual::Text(text) => Some(Cow::Borrowed(text)),
        other => Some(Cow::Owned(other.text().into_owned())),
    }
}

pub(crate) const fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "info",
        Severity::Low => "low",
        Severity::Medium => "medium",
        Severity::High => "high",
        Severity::Critical => "critical",
    }
}

impl Condition {
    pub fn holds(&self, event: &StoredEvent) -> bool {
        match self {
            Self::All(items) => items.iter().all(|c| c.holds(event)),
            Self::Any(items) => items.iter().any(|c| c.holds(event)),
            Self::Not(inner) => !inner.holds(event),
            Self::Field(condition) => condition.holds(event),
        }
    }

    /// The field conditions that made this one hold, with the values they saw. Call it
    /// only when [`holds`](Self::holds) is true.
    pub fn explain(&self, event: &StoredEvent) -> Vec<MatchedCondition> {
        let mut found = Vec::new();
        self.collect(event, false, &mut found);
        found
    }

    /// With `negated`, collects what made the condition not hold.
    fn collect(&self, event: &StoredEvent, negated: bool, found: &mut Vec<MatchedCondition>) {
        match self {
            Self::Not(inner) => inner.collect(event, !negated, found),
            Self::All(items) | Self::Any(items) => {
                let responsible = items.iter().filter(|c| c.holds(event) != negated);
                // One is enough to make "any" hold, and to make "all" fail.
                let one_is_enough = matches!(self, Self::Any(_)) != negated;
                let limit = if one_is_enough { 1 } else { usize::MAX };
                for item in responsible.take(limit) {
                    item.collect(event, negated, found);
                }
            }
            Self::Field(condition) => found.push(condition.matched(event, negated)),
        }
    }
}

impl FieldCondition {
    /// A field the event does not have satisfies only `exists: false`. Even `not_equals`
    /// needs a value to compare.
    fn holds(&self, event: &StoredEvent) -> bool {
        let actual = lookup(event, &self.field);
        if let Test::Exists(expected) = self.test {
            return actual.is_some() == expected;
        }
        actual.is_some_and(|actual| self.test.holds(&actual, self.case_sensitive))
    }

    fn matched(&self, event: &StoredEvent, negated: bool) -> MatchedCondition {
        let operator = self.operator.name();
        MatchedCondition {
            field: self.field.clone(),
            operator: if negated {
                format!("not {operator}")
            } else {
                operator.to_owned()
            },
            expected: shorten(&self.expected, MAX_SHOWN),
            actual: field_text(event, &self.field).map_or_else(
                || "(not in the event)".to_owned(),
                |text| shorten(&text, MAX_SHOWN),
            ),
            event_id: event.id,
        }
    }
}

impl Test {
    fn holds(&self, actual: &Actual, case_sensitive: bool) -> bool {
        match self {
            Self::Exists(expected) => return *expected,
            Self::Greater(limit) => return actual.number().is_some_and(|n| n > *limit),
            Self::Less(limit) => return actual.number().is_some_and(|n| n < *limit),
            Self::InNetwork(networks) => {
                let text = actual.text();
                return networks.iter().any(|n| n.contains(&text));
            }
            _ => {}
        }
        let original = actual.text();
        let text = if case_sensitive {
            Cow::Borrowed(original.as_ref())
        } else {
            fold(&original)
        };
        match self {
            Self::Equals { values, negated } => {
                let equal = |value: &Literal| {
                    value.text == text || value.number.is_some() && value.number == actual.number()
                };
                values.iter().any(equal) != *negated
            }
            Self::Contains(values) => values.iter().any(|v| text.contains(v.as_str())),
            Self::StartsWith(values) => values.iter().any(|v| text.starts_with(v.as_str())),
            Self::EndsWith(values) => values.iter().any(|v| text.ends_with(v.as_str())),
            Self::Matches(patterns) => patterns.iter().any(|p| glob(p, &text)),
            Self::Exists(_) | Self::Greater(_) | Self::Less(_) | Self::InNetwork(_) => false,
        }
    }
}
