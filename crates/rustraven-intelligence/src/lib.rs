//! Indicator lists: reading them and finding their entries in events. Works offline.
//!
//! Three forms are read: one entry per line, CSV with a header, and STIX 2.1 bundles whose
//! patterns compare one property with one value. Anything else is reported, not guessed.

mod read;

use std::{collections::HashMap, net::IpAddr};

use rustraven_core::{StoredEvent, Timestamp, fields};

pub use read::parse;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IndicatorKind {
    Address,
    Domain,
    Sha256,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Indicator {
    pub kind: IndicatorKind,
    /// In lower case, without disguises such as `[.]`.
    pub value: String,
    /// The list it is from.
    pub source: String,
    pub description: Option<String>,
    pub valid_until: Option<Timestamp>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedList {
    pub indicators: Vec<Indicator>,
    /// What was left out and why.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// The event's field that contains the value.
    pub field: String,
    pub indicator: Indicator,
}

/// Recognises a single value. `None` when it is none of the known kinds.
fn classify(text: &str) -> Option<Result<(IndicatorKind, String), &'static str>> {
    let text = text
        .trim()
        .replace("[.]", ".")
        .replace("(.)", ".")
        .replace("[:]", ":");
    let text = text.to_ascii_lowercase();
    if let Ok(address) = text.parse::<IpAddr>() {
        let local = match address {
            IpAddr::V4(ip) => {
                ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified()
            }
            IpAddr::V6(ip) => {
                ip.is_loopback()
                    || ip.is_unique_local()
                    || ip.is_unicast_link_local()
                    || ip.is_unspecified()
            }
        };
        return Some(if local {
            Err("is an address inside local networks")
        } else {
            Ok((IndicatorKind::Address, address.to_string()))
        });
    }
    if text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(Ok((IndicatorKind::Sha256, text)));
    }
    let labels: Vec<_> = text.trim_end_matches('.').split('.').collect();
    let label = |l: &&str| {
        !l.is_empty()
            && l.len() <= 63
            && l.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let domain = labels.len() >= 2
        && labels.iter().all(label)
        && labels
            .last()
            .is_some_and(|l| l.bytes().any(|b| b.is_ascii_alphabetic()));
    domain.then(|| Ok((IndicatorKind::Domain, labels.join("."))))
}

/// Finds listed values in events.
#[derive(Debug, Clone, Default)]
pub struct IndicatorSet(HashMap<(IndicatorKind, String), Vec<Indicator>>);

impl IndicatorSet {
    pub fn extend(&mut self, indicators: impl IntoIterator<Item = Indicator>) {
        for indicator in indicators {
            let key = (indicator.kind, indicator.value.clone());
            self.0.entry(key).or_default().push(indicator);
        }
    }

    /// Every entry that was valid `at` that time and appears in the event. A listed domain
    /// also matches its subdomains.
    pub fn matches(&self, event: &StoredEvent, at: Timestamp) -> Vec<Match> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let text = |field: &str| event.normalized.get(field).and_then(|v| v.as_str());
        let mut found = Vec::new();
        let mut look = |field: &str, kind, value: &str| {
            let listed = self.0.get(&(kind, value.to_owned())).into_iter().flatten();
            found.extend(
                listed
                    .filter(|i| i.valid_until.is_none_or(|until| at < until))
                    .map(|indicator| Match {
                        field: field.to_owned(),
                        indicator: indicator.clone(),
                    }),
            );
        };
        if let Some(address) = text(fields::REMOTE_ADDRESS) {
            look(fields::REMOTE_ADDRESS, IndicatorKind::Address, address);
        }
        for address in text(fields::DNS_ADDRESSES)
            .into_iter()
            .flat_map(|a| a.split(", "))
        {
            look(fields::DNS_ADDRESSES, IndicatorKind::Address, address);
        }
        if let Some(name) = text(fields::DNS_NAME) {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            let mut rest = Some(name.as_str());
            while let Some(domain) = rest {
                look(fields::DNS_NAME, IndicatorKind::Domain, domain);
                rest = domain.split_once('.').map(|(_, parent)| parent);
            }
        }
        if let Some(hash) = text(fields::FILE_SHA256) {
            look(fields::FILE_SHA256, IndicatorKind::Sha256, hash);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use rustraven_core::{EventKind, EventSource, Severity};
    use serde_json::json;

    use super::*;

    fn event(normalized: serde_json::Value) -> StoredEvent {
        StoredEvent {
            id: 1,
            kind: EventKind::DnsQuery,
            severity: Severity::Info,
            source: EventSource {
                collector: "test".into(),
                provider: "test".into(),
                event_id: 1,
            },
            occurred_at: Timestamp::from_micros(5),
            recorded_at: Timestamp::from_micros(5),
            process: None,
            summary: String::new(),
            normalized,
            raw: None,
        }
    }

    #[test]
    fn plain_lists_match_with_their_source() {
        let text = "# comment\n203.0.113[.]9\nEvil.example\n10.0.0.1\nnot an indicator\n";
        let list = parse(text, "list");
        assert_eq!(list.indicators.len(), 2);
        assert_eq!(list.problems.len(), 2, "{:?}", list.problems);
        let mut set = IndicatorSet::default();
        set.extend(list.indicators);
        let at = Timestamp::from_micros(5);
        let hits = |value| set.matches(&event(value), at).len();
        assert_eq!(hits(json!({"network.remote_address": "203.0.113.9"})), 1);
        assert_eq!(hits(json!({"dns.name": "a.b.evil.example"})), 1);
        assert_eq!(hits(json!({"dns.name": "notevil.example"})), 0);
    }

    #[test]
    fn stix_and_csv_are_read_and_expire() {
        let stix = json!({"type": "bundle", "objects": [
            {"type": "indicator", "name": "C2", "valid_until": "1970-01-01T00:00:01Z",
             "pattern": "[ipv4-addr:value = '203.0.113.9']"},
            {"type": "indicator", "pattern": "[a:b = 'x' AND c:d = 'y']"},
            {"type": "malware"}
        ]});
        let list = parse(&stix.to_string(), "stix");
        assert_eq!((list.indicators.len(), list.problems.len()), (1, 1));
        let mut set = IndicatorSet::default();
        set.extend(list.indicators);
        let event = event(json!({"network.remote_address": "203.0.113.9"}));
        assert_eq!(
            set.matches(&event, Timestamp::from_micros(999_999)).len(),
            1
        );
        assert_eq!(
            set.matches(&event, Timestamp::from_micros(1_000_000)).len(),
            0
        );

        let csv = parse("type,indicator,note\nip,203.0.113.9,\"a, b\"\n", "csv");
        assert_eq!(csv.indicators[0].description.as_deref(), Some("a, b"));
    }

    #[test]
    fn damaged_lists_never_panic() {
        let stix = r#"{"type":"bundle","objects":[{"type":"indicator","pattern":"[é:x = '1']"}]}"#;
        for text in [
            stix,
            "a,\"b\nindicator,\"",
            "\u{0}\u{fffd},,,\n\"\"\"",
            "[[[[",
        ] {
            for (end, _) in text.char_indices() {
                parse(&text[..end], "x");
            }
        }
    }
}
