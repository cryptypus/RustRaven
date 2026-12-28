//! Turns YAML into a [`Rule`], explaining every problem on the way.

use rustraven_core::Severity;

use crate::{
    Diagnostic, Rule,
    condition::severity_name,
    diagnostic::Position,
    read_logic,
    reader::{Group, Reader},
    rule::SCHEMA,
    yaml::{self, Value},
};

const KEYS: &[&str] = &[
    "schema",
    "id",
    "name",
    "description",
    "version",
    "severity",
    "severity_reason",
    "confidence",
    "enabled",
    "tags",
    "references",
    "source",
    "conditions",
    "count",
    "sequence",
    "evidence",
    "false_positives",
];

/// The rule if it has no errors, and all diagnostics in order of place.
pub(crate) fn read(text: &str) -> (Option<Rule>, Vec<Diagnostic>) {
    let root = match yaml::parse(text) {
        Ok(root) => root,
        Err(diagnostic) => return (None, vec![explain(diagnostic, text)]),
    };
    let mut reader = Reader::default();
    let rule = reader
        .group(&root, "A rule", KEYS)
        .and_then(|group| rule(&mut reader, &group, text));
    let mut diagnostics = reader.diagnostics;
    diagnostics.sort_by_key(|d| (d.line, d.column));
    let usable = !diagnostics.iter().any(Diagnostic::is_error);
    (rule.filter(|_| usable), diagnostics)
}

/// The ID and its place, even if other parts of the rule are wrong.
pub(crate) fn id(text: &str) -> Option<(String, Position)> {
    let Value::Map(entries) = yaml::parse(text).ok()?.value else {
        return None;
    };
    let (_, node) = entries.into_iter().find(|(key, _)| key.text == "id")?;
    match node.value {
        Value::Scalar { text, .. } => Some((text, node.at)),
        _ => None,
    }
}

/// Adds advice for the two mistakes that are easy to make and hard to understand.
fn explain(mut diagnostic: Diagnostic, text: &str) -> Diagnostic {
    let line = text
        .lines()
        .nth(diagnostic.line.saturating_sub(1) as usize)
        .unwrap_or_default();
    if diagnostic.message.contains("escape") {
        diagnostic
            .message
            .push_str(" Write Windows paths in single quotes.");
    } else if line
        .trim_start_matches(|c: char| c.is_whitespace() && c != '\t')
        .starts_with('\t')
    {
        diagnostic
            .message
            .push_str(" Indent with spaces, not tabs.");
    }
    diagnostic
}

/// Reads everything before giving up on anything, so that all problems are reported.
fn rule(reader: &mut Reader, group: &Group, text: &str) -> Option<Rule> {
    let schema = reader.required(group, "schema", "Add `schema: 1`.");
    if let Some(node) = schema
        && let Some(version) = reader.integer(node, "schema", 1, u32::MAX)
        && version != SCHEMA
    {
        let message = format!(
            "This rule uses version {version} of the rule language. This RustRaven reads \
             version {SCHEMA}."
        );
        reader.error(node.at, message);
    }
    let id = reader
        .required(group, "id", "Add a short unique name, such as `my-rule`.")
        .and_then(|node| {
            let id = reader.text(node, "id", 64)?;
            let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            if !id.chars().all(valid) || id.starts_with('-') || id.ends_with('-') {
                let message =
                    "An ID has only lowercase letters, digits and hyphens, such as `my-rule`.";
                reader.error(node.at, message);
            }
            Some(id)
        });
    let name = reader
        .required(group, "name", "Add a name people will recognise.")
        .and_then(|node| reader.text(node, "name", 120));
    let description = reader
        .required(group, "description", "Say what the rule looks for.")
        .and_then(|node| reader.text(node, "description", 4000));
    let version = reader
        .required(group, "version", "Add `version: 1`.")
        .and_then(|node| reader.integer(node, "version", 1, u32::MAX));
    let severity = reader
        .required(
            group,
            "severity",
            "Use info, low, medium, high or critical.",
        )
        .and_then(|node| {
            let name = reader.choice(node, "severity", &Severity::ALL.map(severity_name))?;
            Severity::ALL
                .into_iter()
                .find(|s| severity_name(*s) == name)
        });
    let severity_reason = reader
        .required(
            group,
            "severity_reason",
            "Say why the severity is what it is.",
        )
        .and_then(|node| reader.text(node, "severity_reason", 2000));
    let confidence = reader
        .required(
            group,
            "confidence",
            "Say how sure the rule is, from 0 to 100.",
        )
        .and_then(|node| reader.integer(node, "confidence", 0, 100))
        .and_then(|value| u8::try_from(value).ok());
    let enabled = group
        .get("enabled")
        .is_none_or(|node| reader.boolean(node, "enabled").unwrap_or(true));
    let tags = reader.optional_texts(group, "tags", 32, 64);
    let references = reader.optional_texts(group, "references", 32, 500);
    let false_positives = group
        .get("false_positives")
        .and_then(|node| reader.text(node, "false_positives", 4000))
        .unwrap_or_default();
    let evidence = group
        .get("evidence")
        .and_then(|node| reader.group(node, "`evidence`", &["include"]))
        .map(|evidence| read_logic::evidence(reader, &evidence))
        .unwrap_or_default();
    let logic = read_logic::logic(reader, group);
    Some(Rule {
        id: id?,
        name: name?,
        description: description?,
        version: version?,
        severity: severity?,
        severity_reason: severity_reason?,
        confidence: confidence?,
        enabled,
        tags,
        references,
        false_positives,
        evidence,
        logic: logic?,
        text: text.to_owned(),
    })
}
