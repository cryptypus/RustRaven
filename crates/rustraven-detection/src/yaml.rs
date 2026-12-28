//! A tree of YAML nodes that know where they were written.
//!
//! Only the plain parts of YAML are accepted. Anchors and aliases can make a small file
//! expand without limit, and tags can change what a value is, so all three are refused.

use saphyr_parser::{Event, Marker, Parser, ScalarStyle};

use crate::diagnostic::{Diagnostic, Position};

/// Enough for any rule. The built-in ones are about 2 KB.
pub(crate) const MAX_BYTES: usize = 64 * 1024;
const MAX_DEPTH: usize = 24;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Node {
    pub at: Position,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Scalar {
        text: String,
        /// Written without quotes, so `5` is a number and `true` is a boolean.
        plain: bool,
    },
    List(Vec<Node>),
    Map(Vec<(Key, Node)>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Key {
    pub at: Position,
    pub text: String,
}

impl Node {
    /// What the node is, for messages.
    pub fn describe(&self) -> &'static str {
        match &self.value {
            Value::Scalar { text, plain: true } if is_empty(text) => "nothing",
            Value::Scalar { text, plain: true } if text.parse::<f64>().is_ok() => "a number",
            Value::Scalar { text, plain: true } if boolean(text).is_some() => "true or false",
            Value::Scalar { .. } => "text",
            Value::List(_) => "a list",
            Value::Map(_) => "a group of settings",
        }
    }

    pub fn is_nothing(&self) -> bool {
        matches!(&self.value, Value::Scalar { text, plain: true } if is_empty(text))
    }
}

fn is_empty(text: &str) -> bool {
    matches!(text, "" | "~" | "null")
}

pub(crate) fn boolean(text: &str) -> Option<bool> {
    match text {
        "true" | "True" | "TRUE" => Some(true),
        "false" | "False" | "FALSE" => Some(false),
        _ => None,
    }
}

/// A list or map that has started but not ended.
struct Open {
    node: Node,
    key: Option<Key>,
}

pub(crate) fn parse(text: &str) -> Result<Node, Diagnostic> {
    let start = Position { line: 1, column: 1 };
    if text.len() > MAX_BYTES {
        let message = format!(
            "The rule is {} KB. The limit is {} KB.",
            text.len().div_ceil(1024),
            MAX_BYTES / 1024
        );
        return Err(Diagnostic::error(start, message));
    }
    let mut parser = Parser::new_from_str(text.trim_start_matches('\u{feff}'));
    let mut open: Vec<Open> = Vec::new();
    let mut root: Option<Node> = None;
    while let Some(next) = parser.next_event() {
        let (event, span) = next.map_err(|error| {
            let message = format!("This is not valid YAML: {}.", error.info());
            Diagnostic::error(position(error.marker()), message)
        })?;
        let at = position(&span.start);
        let refuse = |what: &str| Err(Diagnostic::error(at, what.to_owned()));
        let value = match event {
            Event::Alias(_) => {
                return refuse("Aliases (*name) are not supported. Write the value again.");
            }
            Event::Scalar(_, _, anchor, _)
            | Event::SequenceStart(anchor, _)
            | Event::MappingStart(anchor, _)
                if anchor != 0 =>
            {
                return refuse("Anchors (&name) are not supported. Remove the anchor.");
            }
            Event::Scalar(_, _, _, Some(_))
            | Event::SequenceStart(_, Some(_))
            | Event::MappingStart(_, Some(_)) => {
                return refuse("Tags (!name) are not supported. Remove the tag.");
            }
            Event::DocumentStart(_) if root.is_some() => {
                return refuse("A file contains one rule. Put the second one in its own file.");
            }
            Event::SequenceStart(..) | Event::MappingStart(..) => {
                if open.len() == MAX_DEPTH {
                    return refuse(&format!(
                        "This is nested more than {MAX_DEPTH} levels deep."
                    ));
                }
                let value = match event {
                    Event::SequenceStart(..) => Value::List(Vec::new()),
                    _ => Value::Map(Vec::new()),
                };
                open.push(Open {
                    node: Node { at, value },
                    key: None,
                });
                continue;
            }
            Event::Scalar(text, style, ..) => Node {
                at,
                value: Value::Scalar {
                    text: text.into_owned(),
                    plain: style == ScalarStyle::Plain,
                },
            },
            Event::SequenceEnd | Event::MappingEnd => match open.pop() {
                Some(closed) => closed.node,
                None => continue,
            },
            Event::Nothing
            | Event::StreamStart
            | Event::StreamEnd
            | Event::DocumentStart(_)
            | Event::DocumentEnd => continue,
        };
        match open.last_mut() {
            Some(parent) => attach(parent, value)?,
            None => root = Some(value),
        }
    }
    root.ok_or_else(|| Diagnostic::error(start, "The file is empty."))
}

fn attach(parent: &mut Open, node: Node) -> Result<(), Diagnostic> {
    match &mut parent.node.value {
        Value::List(items) => items.push(node),
        Value::Map(entries) => match parent.key.take() {
            Some(key) => entries.push((key, node)),
            None => {
                let Value::Scalar { text, .. } = node.value else {
                    let message = "A name is expected here, not a list or a group.";
                    return Err(Diagnostic::error(node.at, message));
                };
                if let Some((first, _)) = entries.iter().find(|(key, _)| key.text == text) {
                    let message = format!("`{text}` is already set on line {}.", first.at.line);
                    return Err(Diagnostic::error(node.at, message));
                }
                parent.key = Some(Key { at: node.at, text });
            }
        },
        Value::Scalar { .. } => {}
    }
    Ok(())
}

fn position(marker: &Marker) -> Position {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    Position {
        line: count(marker.line().max(1)),
        column: count(marker.col().saturating_add(1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(text: &str) -> (u32, u32, String) {
        let error = parse(text).unwrap_err();
        (error.line, error.column, error.message)
    }

    #[test]
    fn nodes_know_their_place() {
        let root = parse("a: 1\nb:\n  - x\n  - 'true'\n").unwrap();
        let Value::Map(entries) = root.value else {
            panic!()
        };
        let (key, list) = &entries[1];
        assert_eq!((key.at.line, key.at.column), (2, 1));
        let Value::List(items) = &list.value else {
            panic!()
        };
        assert_eq!((items[1].at.line, items[1].at.column), (4, 5));
        assert_eq!(items[1].describe(), "text");
        assert_eq!(entries[0].1.describe(), "a number");
    }

    #[test]
    fn dangerous_yaml_is_refused_at_its_place() {
        assert!(refused("a: &x [1]\nb: [*x, *x]").2.contains("Anchors"));
        assert!(refused("a: !!binary x").2.contains("Tags"));
        assert_eq!(refused("a: 1\n---\nb: 2").0, 2);
        assert_eq!(
            refused("a: 1\na: 2"),
            (2, 1, "`a` is already set on line 1.".into())
        );
        // The parser refuses this itself before the limit here applies.
        assert!(!refused(&"[".repeat(5_000)).2.is_empty());
        assert!(refused(&"- ".repeat(5_000)).2.contains("nested"));
        assert!(refused(&"a".repeat(MAX_BYTES + 1)).2.contains("limit"));
        assert!(refused("").2.contains("empty"));
        assert_eq!(refused("a: 1\nb: 'unclosed").0, 2);
    }
}
