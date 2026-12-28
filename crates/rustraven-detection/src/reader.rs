//! Typed access to YAML nodes that records a diagnostic for everything unexpected.

use crate::{
    Diagnostic,
    diagnostic::Position,
    rule::{Span, suggestion},
    yaml::{Key, Node, Value, boolean},
};

const MAX_SPAN_SECONDS: i64 = 24 * 60 * 60;

#[derive(Default)]
pub(crate) struct Reader {
    pub diagnostics: Vec<Diagnostic>,
}

/// The settings inside a YAML map.
pub(crate) struct Group<'a> {
    pub at: Position,
    pub name: String,
    pub entries: &'a [(Key, Node)],
}

impl<'a> Group<'a> {
    pub fn get(&self, key: &str) -> Option<&'a Node> {
        self.key(key).map(|(_, node)| node)
    }

    pub fn key(&self, key: &str) -> Option<&'a (Key, Node)> {
        self.entries.iter().find(|(k, _)| k.text == key)
    }
}

impl Reader {
    pub fn error(&mut self, at: Position, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic::error(at, message));
    }

    pub fn warning(&mut self, at: Position, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic::warning(at, message));
    }

    fn wrong_type(&mut self, node: &Node, key: &str, expected: &str) {
        let found = node.describe();
        self.error(node.at, format!("`{key}` must be {expected}, not {found}."));
    }

    /// `name` starts a sentence, such as "A rule".
    pub fn group<'a>(&mut self, node: &'a Node, name: &str, known: &[&str]) -> Option<Group<'a>> {
        let Value::Map(entries) = &node.value else {
            let found = node.describe();
            self.error(
                node.at,
                format!("{name} must be a group of settings, not {found}."),
            );
            return None;
        };
        for (key, _) in entries {
            if !known.contains(&key.text.as_str()) {
                let mut message = format!("{name} has no setting `{}`.", key.text);
                let hint = suggestion(&key.text, known.iter().copied());
                if hint.is_empty() {
                    message.push_str(&format!(" The settings are {}.", known.join(", ")));
                } else {
                    message.push_str(&hint);
                }
                self.error(key.at, message);
            }
        }
        Some(Group {
            at: node.at,
            name: name.to_owned(),
            entries,
        })
    }

    pub fn required<'a>(&mut self, group: &Group<'a>, key: &str, hint: &str) -> Option<&'a Node> {
        let node = group.get(key);
        if node.is_none() {
            self.error(group.at, format!("{} needs `{key}`. {hint}", group.name));
        }
        node
    }

    pub fn text(&mut self, node: &Node, key: &str, max_chars: usize) -> Option<String> {
        let Value::Scalar { text, .. } = &node.value else {
            self.wrong_type(node, key, "text");
            return None;
        };
        let text = text.trim();
        if node.is_nothing() || text.is_empty() {
            self.error(node.at, format!("`{key}` is empty."));
            return None;
        }
        let length = text.chars().count();
        if length > max_chars {
            let message = format!("`{key}` has {length} characters. The limit is {max_chars}.");
            self.error(node.at, message);
            return None;
        }
        Some(text.to_owned())
    }

    pub fn integer(&mut self, node: &Node, key: &str, min: u32, max: u32) -> Option<u32> {
        let range = if max == u32::MAX {
            format!("a whole number of {min} or more")
        } else {
            format!("a whole number from {min} to {max}")
        };
        match &node.value {
            Value::Scalar { text, plain: true } => {
                let value = text.parse().ok().filter(|n| (min..=max).contains(n));
                if value.is_none() {
                    self.error(node.at, format!("`{key}` must be {range}, not `{text}`."));
                }
                value
            }
            Value::Scalar { text, plain: false } if text.parse::<f64>().is_ok() => {
                self.error(
                    node.at,
                    format!("`{key}` must be {range}. Remove the quotes."),
                );
                None
            }
            _ => {
                self.wrong_type(node, key, &range);
                None
            }
        }
    }

    pub fn boolean(&mut self, node: &Node, key: &str) -> Option<bool> {
        let value = match &node.value {
            Value::Scalar { text, plain: true } => boolean(text),
            _ => None,
        };
        if value.is_none() {
            self.wrong_type(node, key, "true or false");
        }
        value
    }

    /// One of the known words.
    pub fn choice<'a>(&mut self, node: &Node, key: &str, known: &[&'a str]) -> Option<&'a str> {
        let text = self.text(node, key, 200)?;
        let found = known.iter().find(|word| **word == text).copied();
        if found.is_none() {
            let hint = suggestion(&text, known.iter().copied());
            let known = known.join(", ");
            self.error(
                node.at,
                format!("`{text}` is not a known value of `{key}`.{hint} Use one of: {known}."),
            );
        }
        found
    }

    /// Such as `60s`, `5m` or `1h`.
    pub fn span(&mut self, node: &Node, key: &str) -> Option<Span> {
        let text = self.text(node, key, 32)?;
        let unit = text.chars().last().and_then(|unit| match unit {
            's' => Some(1),
            'm' => Some(60),
            'h' => Some(3600),
            _ => None,
        });
        let digits = text.trim_end_matches(['s', 'm', 'h']);
        let seconds = unit
            .filter(|_| digits.len() + 1 == text.len())
            .and_then(|unit| digits.trim().parse::<i64>().ok()?.checked_mul(unit));
        match seconds {
            Some(seconds @ 1..=MAX_SPAN_SECONDS) => Some(Span {
                micros: seconds * 1_000_000,
                text,
            }),
            Some(_) => {
                self.error(node.at, format!("`{key}` must be from 1s to 24h."));
                None
            }
            None => {
                let message = format!(
                    "`{key}` must be a length of time such as 60s, 5m or 1h, not `{text}`."
                );
                self.error(node.at, message);
                None
            }
        }
    }

    /// One value or a list of them, each with its place.
    pub fn values<'a>(&mut self, node: &'a Node, key: &str, max: usize) -> Option<Vec<&'a Node>> {
        let items = match &node.value {
            Value::List(items) => items.iter().collect(),
            _ => vec![node],
        };
        if items.is_empty() {
            self.error(node.at, format!("`{key}` is an empty list."));
            return None;
        }
        if items.len() > max {
            let message = format!("`{key}` has {} values. The limit is {max}.", items.len());
            self.error(node.at, message);
            return None;
        }
        Some(items)
    }

    pub fn optional_texts(
        &mut self,
        group: &Group,
        key: &str,
        max: usize,
        max_chars: usize,
    ) -> Vec<String> {
        let Some(node) = group.get(key) else {
            return Vec::new();
        };
        match &node.value {
            Value::List(items) if items.is_empty() => Vec::new(),
            Value::List(_) => self
                .values(node, key, max)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|item| self.text(item, key, max_chars))
                .collect(),
            _ => {
                self.wrong_type(node, key, "a list, such as [one, two]");
                Vec::new()
            }
        }
    }
}
