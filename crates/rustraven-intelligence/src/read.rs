use std::time::{Duration, UNIX_EPOCH};

use rustraven_core::Timestamp;
use serde_json::Value;

use crate::{Indicator, ParsedList, classify};

const MAX_INDICATORS: usize = 500_000;
const MAX_PROBLEMS: usize = 200;
const VALUE_COLUMNS: &[&str] = &[
    "indicator",
    "value",
    "ioc",
    "ip",
    "ip_address",
    "domain",
    "sha256",
    "sha256_hash",
];
const NOTE_COLUMNS: &[&str] = &["description", "note", "comment", "threat", "name"];

/// Reads a list in any of the supported forms.
pub fn parse(content: &str, source: &str) -> ParsedList {
    let content = content.trim_start_matches('\u{feff}').trim_start();
    let mut list = ParsedList::default();
    if content.starts_with('{') {
        match serde_json::from_str::<Value>(content) {
            Ok(bundle) => stix(&bundle, source, &mut list),
            Err(error) => list.problems.push(format!("not readable as JSON: {error}")),
        }
        return list;
    }
    let mut lines = content.lines().enumerate().filter(|(_, line)| {
        let line = line.trim();
        !line.is_empty() && !line.starts_with(['#', ';'])
    });
    let header = lines
        .clone()
        .next()
        .map(|(_, line)| csv(&line.to_ascii_lowercase()));
    let column = |names: &[&str]| {
        let header = header.as_ref().filter(|h| h.len() > 1)?;
        header
            .iter()
            .position(|name| names.contains(&name.as_str()))
    };
    if let Some(value) = column(VALUE_COLUMNS) {
        let note = column(NOTE_COLUMNS);
        lines.next();
        for (number, line) in lines {
            let cells = csv(line);
            let description = note.and_then(|n| cells.get(n)).filter(|t| !t.is_empty());
            let text = cells.get(value).map(String::as_str).unwrap_or_default();
            add(&mut list, number, text, source, description.cloned(), None);
        }
    } else {
        for (number, line) in lines {
            // Hosts files put the domain second, after an address of this computer.
            let mut words = line
                .split('#')
                .next()
                .unwrap_or_default()
                .split_whitespace();
            let first = words.next().unwrap_or_default();
            let text = match first {
                "0.0.0.0" | "127.0.0.1" => words.next().unwrap_or(first),
                _ => line.split('#').next().unwrap_or_default(),
            };
            add(&mut list, number, text, source, None, None);
        }
    }
    list
}

fn add(
    list: &mut ParsedList,
    line: usize,
    text: &str,
    source: &str,
    description: Option<String>,
    valid_until: Option<Timestamp>,
) {
    let reason = match classify(text) {
        _ if list.indicators.len() == MAX_INDICATORS => "is beyond the limit of 500,000",
        Some(Ok((kind, value))) => {
            list.indicators.push(Indicator {
                kind,
                value,
                source: source.to_owned(),
                description,
                valid_until,
            });
            return;
        }
        Some(Err(reason)) => reason,
        None => "is not an address, a domain or a SHA-256 hash",
    };
    if list.problems.len() < MAX_PROBLEMS {
        let text: String = text.trim().chars().take(80).collect();
        list.problems
            .push(format!("line {}: {text:?} {reason}", line + 1));
    }
}

/// One line of CSV. Quoted cells may contain commas and doubled quotation marks.
fn csv(line: &str) -> Vec<String> {
    let mut cells = vec![String::new()];
    let mut quoted = false;
    let mut characters = line.chars().peekable();
    while let Some(c) = characters.next() {
        let cell = cells.len() - 1;
        match c {
            '"' if quoted && characters.peek() == Some(&'"') => {
                characters.next();
                cells[cell].push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => cells.push(String::new()),
            c => cells[cell].push(c),
        }
    }
    cells.iter().map(|cell| cell.trim().to_owned()).collect()
}

fn stix(bundle: &Value, source: &str, list: &mut ParsedList) {
    let objects = bundle.get("objects").and_then(Value::as_array);
    if objects.is_none() {
        list.problems
            .push("it is JSON, but not a STIX bundle".to_owned());
    }
    for (number, object) in objects.into_iter().flatten().enumerate() {
        let text = |name: &str| object.get(name).and_then(Value::as_str);
        if text("type") != Some("indicator") {
            continue;
        }
        let pattern = text("pattern").unwrap_or_default();
        match simple_value(pattern) {
            Some(value) => {
                let description = text("name").or_else(|| text("description"));
                let until = text("valid_until").and_then(rfc3339);
                add(
                    list,
                    number,
                    value,
                    source,
                    description.map(str::to_owned),
                    until,
                );
            }
            None if list.problems.len() < MAX_PROBLEMS => {
                let pattern: String = pattern.chars().take(80).collect();
                list.problems
                    .push(format!("the pattern {pattern:?} is not supported"));
            }
            None => {}
        }
    }
}

/// The value in `[property = 'value']`, if the pattern is nothing more than that.
fn simple_value(pattern: &str) -> Option<&str> {
    let inner = pattern.trim().strip_prefix('[')?.strip_suffix(']')?;
    let (property, value) = inner.split_once('=')?;
    let value = value.trim().strip_prefix('\'')?.strip_suffix('\'')?;
    let known = ["ipv4-addr:value", "ipv6-addr:value", "domain-name:value"];
    let property = property.trim();
    let hash = property.starts_with("file:hashes.") && property.contains("256");
    (!value.contains('\'') && (known.contains(&property) || hash)).then_some(value)
}

/// `2026-01-31T12:00:00Z`, with fractions of a second ignored.
fn rfc3339(text: &str) -> Option<Timestamp> {
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<u64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if !text.ends_with('Z') || year < 1970 || !(1..=12).contains(&month) || !(1..=31).contains(&day)
    {
        return None;
    }
    // Days since 1970 by the usual civil calendar formula, with years starting in March.
    let y = if month <= 2 { year - 1 } else { year };
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = y * 365 + y / 4 - y / 100 + y / 400 + day_of_year - 719_468;
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second;
    Some((UNIX_EPOCH + Duration::from_secs(seconds)).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_convert_exactly() {
        let seconds = |text| rfc3339(text).map(|t| t.as_micros() / 1_000_000);
        assert_eq!(seconds("1970-01-01T00:00:01Z"), Some(1));
        assert_eq!(seconds("2024-02-29T12:00:00.5Z"), Some(1_709_208_000));
        assert_eq!(seconds("2024-13-01T00:00:00Z"), None);
    }
}
