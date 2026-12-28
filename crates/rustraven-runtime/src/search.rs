use std::collections::HashMap;

use rustraven_core::{EventKind, Severity};
use rustraven_ipc::{FoundConnection, SearchResults};
use rustraven_platform::{Connection, Endpoint, ImagePath};
use rustraven_process::{ProcessInfo, ProcessSnapshot};
use rustraven_storage::{AlertFilter, EventFilter};

const MAX_RESULTS: u32 = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Term {
    /// Matches a process by name, path or PID, and a connection by address.
    Any(String),
    Name(String),
    Path(String),
    Pid(u32),
    Address(String),
    Port(u16),
    Severity(Severity),
    Event(EventKind),
    EventId(u32),
    Source(String),
    Rule(String),
}

/// A search such as `process:chrome port:443`. All terms must match, and text matches
/// ignore case. Terms about processes also narrow down connections, through their owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Query(Vec<Term>);

impl Query {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        split(text)?
            .into_iter()
            .map(term)
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// Terms that are only about processes would list every connection of each match.
    pub(crate) fn needs_connections(&self) -> bool {
        self.0
            .iter()
            .any(|term| matches!(term, Term::Any(_) | Term::Address(_) | Term::Port(_)))
    }

    pub(crate) fn run(
        &self,
        snapshot: ProcessSnapshot,
        connections: Vec<Connection>,
        limit: u32,
    ) -> SearchResults {
        let limit = limit.min(MAX_RESULTS) as usize;
        let owners: HashMap<u32, &ProcessInfo> =
            snapshot.processes.iter().map(|p| (p.key.pid, p)).collect();
        // Windows gives connections that are closed but not yet forgotten to PID 0, which
        // is not their process.
        let owner = |pid: u32| owners.get(&pid).copied().filter(|_| pid != 0);
        let mut found: Vec<_> = connections
            .into_iter()
            .filter(|_| self.needs_connections())
            .filter(|c| self.matches_connection(c, owner(c.pid)))
            .collect();
        let total_connections = found.len() as u32;
        found.truncate(limit);
        let connections = found
            .into_iter()
            .map(|connection| FoundConnection {
                process: owner(connection.pid).cloned(),
                connection,
            })
            .collect();

        let mut processes = snapshot.processes;
        processes.retain(|process| self.matches_process(process));
        let total_processes = processes.len() as u32;
        processes.truncate(limit);
        SearchResults {
            processes,
            total_processes,
            connections,
            total_connections,
            events: Vec::new(),
            alerts: Vec::new(),
        }
    }

    /// The same search over stored events, or `None` when a term cannot apply to them.
    pub(crate) fn events(&self) -> Option<EventFilter> {
        let mut filter = EventFilter::default();
        let mut words = Vec::new();
        for term in &self.0 {
            match term {
                // Every value of an event is searched, so the kind of term only matters
                // for what cannot be found that way.
                Term::Any(t) | Term::Name(t) | Term::Path(t) | Term::Address(t) => {
                    words.push(t.as_str());
                }
                Term::Pid(pid) => filter.pid = Some(*pid),
                Term::Severity(severity) => filter.min_severity = Some(*severity),
                Term::Event(kind) => filter.kinds.push(*kind),
                Term::EventId(id) => filter.event_id = Some(*id),
                Term::Source(source) => filter.collector = Some(source.clone()),
                Term::Port(_) | Term::Rule(_) => return None,
            }
        }
        filter.text = (!words.is_empty()).then(|| words.join(" "));
        (!self.0.is_empty()).then_some(filter)
    }

    /// Alerts are found by severity and rule.
    pub(crate) fn alerts(&self) -> Option<AlertFilter> {
        let mut filter = AlertFilter::default();
        for term in &self.0 {
            match term {
                Term::Severity(severity) => filter.min_severity = Some(*severity),
                Term::Rule(rule) => filter.rule_id = Some(rule.clone()),
                _ => return None,
            }
        }
        (!self.0.is_empty()).then_some(filter)
    }

    fn matches_process(&self, process: &ProcessInfo) -> bool {
        !self.0.is_empty()
            && self.0.iter().all(|term| match term {
                Term::Any(text) => {
                    has_name(process, text)
                        || has_path(process, text)
                        || process.key.pid.to_string() == *text
                }
                _ => is_owner(term, Some(process)),
            })
    }

    fn matches_connection(&self, connection: &Connection, owner: Option<&ProcessInfo>) -> bool {
        let ends = || {
            [Some(&connection.local), connection.remote.as_ref()]
                .into_iter()
                .flatten()
        };
        let has_address = |text: &str| ends().any(|end: &Endpoint| end.address.contains(text));
        self.0.iter().all(|term| match term {
            Term::Any(text) | Term::Address(text) => has_address(text),
            Term::Port(port) => ends().any(|end| end.port == *port),
            _ => is_owner(term, owner),
        })
    }
}

/// Whether a term about processes matches. Other terms never do.
fn is_owner(term: &Term, process: Option<&ProcessInfo>) -> bool {
    process.is_some_and(|process| match term {
        Term::Name(text) => has_name(process, text),
        Term::Path(text) => has_path(process, text),
        Term::Pid(pid) => process.key.pid == *pid,
        _ => false,
    })
}

fn has_name(process: &ProcessInfo, text: &str) -> bool {
    process.name.to_lowercase().contains(text)
}

fn has_path(process: &ProcessInfo, text: &str) -> bool {
    matches!(&process.path, ImagePath::Known { path } if path.to_lowercase().contains(text))
}

fn term(word: String) -> Result<Term, String> {
    let lower = word.to_lowercase();
    let Some((field, value)) = lower.split_once(':') else {
        return Ok(Term::Any(lower));
    };
    // `C:\Windows` is a path and `::1` an address, not filters.
    if field.len() <= 1 || field.chars().any(|c| !c.is_ascii_alphabetic()) {
        return Ok(Term::Any(lower));
    }
    if value.is_empty() {
        return Err(format!("{field}: needs a value"));
    }
    let number = |_| format!("{field}: needs a number, not {value:?}");
    match field {
        "process" => Ok(Term::Name(value.to_owned())),
        "path" => Ok(Term::Path(value.to_owned())),
        "pid" => value.parse().map(Term::Pid).map_err(number),
        "ip" => Ok(Term::Address(value.to_owned())),
        "port" => value.parse().map(Term::Port).map_err(number),
        "id" => value.parse().map(Term::EventId).map_err(number),
        "source" => Ok(Term::Source(value.to_owned())),
        "rule" => Ok(Term::Rule(value.to_owned())),
        "event" => value
            .parse()
            .map(Term::Event)
            .map_err(|_| format!("{field}: {value:?} is not a kind of event")),
        "severity" => Severity::ALL
            .into_iter()
            .find(|s| format!("{s:?}").eq_ignore_ascii_case(value))
            .map(Term::Severity)
            .ok_or_else(|| format!("{field}: use low, medium, high or critical")),
        _ => Err(format!(
            "{field}: is not a filter. Use process:, path:, pid:, ip:, port:, event:, id:, \
             source:, severity: or rule:"
        )),
    }
}

/// Splits on spaces, except inside double quotes.
fn split(text: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if quoted {
        return Err("a quotation mark is not closed".to_owned());
    }
    if !word.is_empty() {
        words.push(word);
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use rustraven_core::{ProcessKey, Timestamp};
    use rustraven_platform::{Protocol, TcpState};
    use rustraven_process::Parent;

    use super::*;

    fn snapshot() -> ProcessSnapshot {
        let process = |pid, name: &str, path| ProcessInfo {
            key: ProcessKey {
                pid,
                created_filetime: Some(1),
            },
            name: name.to_owned(),
            parent: Parent::None,
            path,
            created_at: None,
            session_id: 1,
            threads: 1,
            memory_bytes: 0,
            cpu_percent: None,
        };
        let known = |path: &str| ImagePath::Known {
            path: path.to_owned(),
        };
        ProcessSnapshot {
            taken_at: Timestamp::now(),
            processes: vec![
                process(
                    10,
                    "Editor.exe",
                    known(r"C:\Program Files\Editor\Editor.exe"),
                ),
                process(
                    20,
                    "helper.exe",
                    known(r"C:\Program Files\Editor\helper.exe"),
                ),
                process(30, "csrss.exe", ImagePath::AccessDenied),
            ],
        }
    }

    fn pids(query: &str) -> Vec<u32> {
        let results = Query::parse(query)
            .unwrap()
            .run(snapshot(), Vec::new(), 100);
        results.processes.iter().map(|p| p.key.pid).collect()
    }

    #[test]
    fn terms_combine_and_ignore_case() {
        assert_eq!(pids("EDITOR"), [10, 20]);
        assert_eq!(pids("process:editor"), [10]);
        assert_eq!(pids("pid:30"), [30]);
        assert_eq!(pids(r#"path:"program files" process:helper"#), [20]);
        assert_eq!(pids(r"c:\program"), [10, 20]);
        assert_eq!(pids(""), [0; 0]);
    }

    #[test]
    fn mistakes_are_explained() {
        for (query, expected) in [
            ("hash:abc", "not a filter"),
            ("pid:abc", "needs a number"),
            ("port:99999", "needs a number"),
            ("process:", "needs a value"),
            ("\"open", "not closed"),
        ] {
            let error = Query::parse(query).unwrap_err();
            assert!(error.contains(expected), "{query}: {error}");
        }
    }

    #[test]
    fn the_total_counts_matches_beyond_the_limit() {
        let results = Query::parse("exe").unwrap().run(snapshot(), Vec::new(), 1);
        assert_eq!((results.processes.len(), results.total_processes), (1, 3));
    }

    #[test]
    fn connections_match_by_address_port_and_owner() {
        let connection = |pid, address: &str, port| Connection {
            pid,
            protocol: Protocol::Tcp,
            local: Endpoint {
                address: "192.168.0.2".into(),
                port: 50_000,
            },
            remote: Some(Endpoint {
                address: address.into(),
                port,
            }),
            state: Some(TcpState::Established),
        };
        let all = || {
            vec![
                connection(10, "203.0.113.7", 443),
                connection(20, "203.0.113.7", 80),
                connection(999, "2001:db8::1", 443),
            ]
        };
        let pids = |query: &str| -> Vec<u32> {
            let results = Query::parse(query).unwrap().run(snapshot(), all(), 100);
            results
                .connections
                .iter()
                .map(|found| found.connection.pid)
                .collect()
        };
        assert_eq!(pids("203.0.113"), [10, 20]);
        assert_eq!(pids("port:443"), [10, 999]);
        assert_eq!(pids("ip:203.0.113.7 process:helper"), [20]);
        assert_eq!(pids("2001:db8::1"), [999]);
        // Only about a process, so its connections are not listed.
        assert_eq!(pids("process:editor"), [0; 0]);
    }
}
