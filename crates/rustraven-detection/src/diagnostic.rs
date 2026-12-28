use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A problem in a rule, at a place an editor can show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Diagnostic {
    /// Counted from 1.
    pub line: u32,
    /// Counted from 1, in characters.
    pub column: u32,
    pub severity: DiagnosticSeverity,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DiagnosticSeverity {
    /// The rule cannot be used.
    Error,
    /// The rule works, but probably not as intended.
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Position {
    pub line: u32,
    pub column: u32,
}

impl Diagnostic {
    pub(crate) fn error(at: Position, message: impl Into<String>) -> Self {
        Self::new(at, DiagnosticSeverity::Error, message.into())
    }

    pub(crate) fn warning(at: Position, message: impl Into<String>) -> Self {
        Self::new(at, DiagnosticSeverity::Warning, message.into())
    }

    fn new(at: Position, severity: DiagnosticSeverity, message: String) -> Self {
        Self {
            line: at.line,
            column: at.column,
            severity,
            message,
        }
    }

    pub fn is_error(&self) -> bool {
        self.severity == DiagnosticSeverity::Error
    }
}

/// The candidate that `text` is probably a misspelling of.
pub(crate) fn closest<'a>(
    text: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    // Comparing is quadratic, and nothing this long is a misspelt name.
    if text.len() > 64 {
        return None;
    }
    let text = text.to_lowercase();
    let allowed = (text.chars().count() / 3).clamp(1, 3);
    candidates
        .into_iter()
        .map(|candidate| (distance(&text, candidate), candidate))
        .filter(|(distance, _)| *distance <= allowed)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

/// Number of characters to insert, remove, replace or swap with their neighbour.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut before: Vec<usize> = Vec::new();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut current = vec![i];
        for j in 1..=b.len() {
            let replaced = previous[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut best = replaced.min(previous[j] + 1).min(current[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            current.push(best);
        }
        before = std::mem::replace(&mut previous, current);
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_mistakes_find_the_intended_word() {
        let words = ["equals", "contains", "starts_with", "in", "exists"];
        assert_eq!(closest("equal", words), Some("equals"));
        assert_eq!(closest("contians", words), Some("contains"));
        assert_eq!(closest("startswith", words), Some("starts_with"));
        assert_eq!(closest("regex", words), None);
        assert_eq!(closest("", words), None);
        assert_eq!(closest(&"a".repeat(10_000), words), None);
    }
}
