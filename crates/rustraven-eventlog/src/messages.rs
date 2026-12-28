//! One-line descriptions of records.

use std::collections::HashMap;

use crate::{
    api::{self, Handle},
    record::Record,
};

const LONGEST: usize = 300;
/// More providers than this are rarely seen; their descriptions are then loaded again.
const KEPT_PUBLISHERS: usize = 256;

/// Descriptions are opened once per provider, because opening one reads files.
#[derive(Default)]
pub(crate) struct Messages {
    publishers: HashMap<String, Option<Handle>>,
}

impl Messages {
    pub(crate) fn summary(&mut self, record: &Record, event: &Handle) -> String {
        if self.publishers.len() >= KEPT_PUBLISHERS {
            self.publishers.clear();
        }
        self.publishers
            .entry(record.provider.clone())
            .or_insert_with(|| api::publisher(&record.provider))
            .as_ref()
            .and_then(|publisher| api::message(publisher, event))
            .and_then(|message| first_line(&message))
            .unwrap_or_else(|| format!("Event {} from {}", record.event_id, record.provider))
    }
}

fn first_line(message: &str) -> Option<String> {
    let line = message.lines().map(str::trim).find(|l| !l.is_empty())?;
    match line.char_indices().nth(LONGEST) {
        Some((end, _)) => Some(format!("{}…", line[..end].trim_end())),
        None => Some(line.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_is_one_line_of_bounded_length() {
        assert_eq!(first_line("\r\n  One.\r\n\r\nTwo."), Some("One.".into()));
        assert_eq!(first_line(" \r\n"), None);
        let long = first_line(&"ü".repeat(1000)).unwrap();
        assert_eq!(long.chars().count(), LONGEST + 1);
    }
}
