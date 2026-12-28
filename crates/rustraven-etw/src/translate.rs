//! Turns decoded events into RustRaven's own.

use std::net::IpAddr;

use rustraven_core::{EventKind, EventSource, NewEvent, ProcessKey, Severity, Timestamp, fields};
use serde_json::{Map, Value, json};

use crate::{
    decode::{Decoded, Header, ProcessStart, dns_addresses},
    paths::{Paths, file_name},
    processes::{Known, Processes},
};

/// Windows cuts the name in a process stop event off at this length.
const SHORT_NAME: usize = 14;

pub(crate) struct Translator {
    pub(crate) paths: Paths,
    pub(crate) processes: Processes,
}

/// The parts of an event that depend on its kind.
struct Parts {
    kind: EventKind,
    process: ProcessKey,
    summary: String,
    fields: Map<String, Value>,
    /// Set for facts that another collector can report too. Those are stored once.
    dedup_key: Option<String>,
}

impl Translator {
    /// Returns `None` for an event that is not worth storing.
    pub(crate) fn event(
        &mut self,
        header: &Header,
        decoded: Decoded,
        data: &[u8],
    ) -> Option<NewEvent> {
        let at = header.filetime;
        let parts = match decoded {
            Decoded::ProcessStart(start) => self.started(start, at),
            Decoded::ProcessStop {
                pid,
                created,
                exit_code,
                short_name,
            } => self.stopped(pid, created, exit_code, &short_name),
            Decoded::ImageLoad { pid, image } => self.loaded(pid, &image, at)?,
            Decoded::DnsCompleted {
                name,
                query_type,
                status,
                results,
            } => self.looked_up(header.pid, at, name, query_type, status, &results),
            Decoded::Connection {
                pid,
                accepted,
                local,
                remote,
            } => self.connected(pid, at, accepted, local, remote),
        };
        Some(NewEvent {
            kind: parts.kind,
            severity: Severity::Info,
            source: EventSource {
                collector: crate::ID.to_owned(),
                provider: header.provider.name().to_owned(),
                event_id: header.id.into(),
            },
            occurred_at: Timestamp::from_filetime(at),
            process: Some(parts.process),
            summary: parts.summary,
            normalized: Value::Object(parts.fields),
            raw: Some(raw(header, data)),
            dedup_key: parts.dedup_key,
        })
    }

    fn started(&mut self, start: ProcessStart, at: u64) -> Parts {
        let path = self.paths.resolve(&start.image);
        let process = Known {
            created: start.created,
            name: file_name(&path).to_owned(),
            path: Some(path),
        };
        let mut fields = identity(start.pid, Some(&process));
        fields.insert(fields::PARENT_PID.into(), start.parent_pid.into());
        let parent = self.processes.get(start.parent_pid, at);
        if let Some(parent) = parent {
            let filetime = parent.created.to_string();
            fields.insert(fields::PARENT_FILETIME.into(), filetime.into());
            fields.insert(fields::PARENT_NAME.into(), parent.name.clone().into());
            if let Some(path) = &parent.path {
                fields.insert(fields::PARENT_PATH.into(), path.clone().into());
            }
        }
        let summary = format!(
            "{} was started by {}",
            title(start.pid, Some(&process)),
            title(start.parent_pid, parent)
        );
        fields.insert(own("SessionID"), start.session.into());
        if let Some(elevated) = start.elevated {
            fields.insert(own("ProcessTokenIsElevated"), elevated.into());
        }
        if let Some(label) = start.label {
            fields.insert(own("MandatoryLabel"), label.into());
        }
        if let Some(package) = start.package {
            fields.insert(own("PackageFullName"), package.into());
        }
        self.processes.started(start.pid, process);
        Parts {
            dedup_key: Some(format!("process-start:{}:{}", start.pid, start.created)),
            kind: EventKind::ProcessCreated,
            process: ProcessKey {
                pid: start.pid,
                created_filetime: Some(start.created),
            },
            summary,
            fields,
        }
    }

    fn stopped(&mut self, pid: u32, created: u64, exit_code: u32, short_name: &str) -> Parts {
        let process = self.processes.stopped(pid, created).or_else(|| {
            let complete = !short_name.is_empty() && short_name.len() < SHORT_NAME;
            complete.then(|| Known {
                created,
                name: short_name.to_owned(),
                path: None,
            })
        });
        let mut fields = identity(pid, process.as_ref());
        fields.insert(fields::PROCESS_EXIT_CODE.into(), exit_code.into());
        Parts {
            dedup_key: Some(format!("process-end:{pid}:{created}")),
            kind: EventKind::ProcessTerminated,
            process: ProcessKey {
                pid,
                created_filetime: Some(created),
            },
            summary: format!(
                "{} ended with code {}",
                title(pid, process.as_ref()),
                code(exit_code)
            ),
            fields,
        }
    }

    /// Windows' own files are loaded by every process, thousands of times a minute, so only
    /// others are reported.
    fn loaded(&mut self, pid: u32, image: &str, at: u64) -> Option<Parts> {
        let path = self.paths.resolve(image);
        if self.paths.is_windows(&path) || !self.processes.first_load(pid, &path) {
            return None;
        }
        let process = self.processes.get(pid, at);
        let mut fields = identity(pid, process);
        fields.insert(fields::FILE_NAME.into(), file_name(&path).into());
        let summary = format!("{} loaded {}", title(pid, process), file_name(&path));
        fields.insert(fields::FILE_PATH.into(), path.into());
        Some(Parts {
            dedup_key: None,
            kind: EventKind::ImageLoaded,
            process: self.processes.key(pid, at),
            summary,
            fields,
        })
    }

    fn looked_up(
        &self,
        pid: u32,
        at: u64,
        name: String,
        query_type: u32,
        status: u32,
        results: &str,
    ) -> Parts {
        let process = self.processes.get(pid, at);
        let mut fields = identity(pid, process);
        let addresses = dns_addresses(results)
            .iter()
            .map(IpAddr::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let outcome = match (status, addresses.is_empty()) {
            (0, false) => format!(": {addresses}"),
            (0, true) => String::new(),
            (status, _) => format!(": failed with error {status}"),
        };
        let summary = format!("{} looked up {name}{outcome}", title(pid, process));
        fields.insert(fields::DNS_NAME.into(), name.into());
        if !addresses.is_empty() {
            fields.insert(fields::DNS_ADDRESSES.into(), addresses.into());
        }
        fields.insert(own("QueryType"), query_type.into());
        fields.insert(own("QueryStatus"), status.into());
        if !results.is_empty() {
            fields.insert(own("QueryResults"), results.into());
        }
        Parts {
            dedup_key: None,
            kind: EventKind::DnsQuery,
            process: self.processes.key(pid, at),
            summary,
            fields,
        }
    }

    fn connected(
        &self,
        pid: u32,
        at: u64,
        accepted: bool,
        local: (IpAddr, u16),
        remote: (IpAddr, u16),
    ) -> Parts {
        let process = self.processes.get(pid, at);
        let mut fields = identity(pid, process);
        for (name, value) in [
            (fields::NETWORK_PROTOCOL, json!("tcp")),
            (fields::LOCAL_ADDRESS, json!(local.0.to_string())),
            (fields::LOCAL_PORT, json!(local.1)),
            (fields::REMOTE_ADDRESS, json!(remote.0.to_string())),
            (fields::REMOTE_PORT, json!(remote.1)),
        ] {
            fields.insert(name.into(), value);
        }
        let direction = if accepted { "inbound" } else { "outbound" };
        fields.insert(own("Direction"), direction.into());
        let verb = if accepted {
            "accepted a connection from"
        } else {
            "connected to"
        };
        let address = std::net::SocketAddr::from(remote);
        Parts {
            dedup_key: None,
            kind: EventKind::NetworkConnection,
            process: self.processes.key(pid, at),
            summary: format!("{} {verb} {address}", title(pid, process)),
            fields,
        }
    }
}

fn own(name: &str) -> String {
    format!("{}{name}", fields::DATA_PREFIX)
}

fn identity(pid: u32, process: Option<&Known>) -> Map<String, Value> {
    let mut fields = Map::new();
    fields.insert(fields::PROCESS_PID.into(), pid.into());
    if let Some(process) = process {
        fields.insert(fields::PROCESS_NAME.into(), process.name.clone().into());
        if let Some(path) = &process.path {
            fields.insert(fields::PROCESS_PATH.into(), path.clone().into());
        }
    }
    fields
}

fn title(pid: u32, process: Option<&Known>) -> String {
    match process {
        Some(process) => format!("{} ({pid})", process.name),
        None => format!("Process {pid}"),
    }
}

/// Small codes are numbers that a program chose; large ones are Windows status codes.
fn code(exit_code: u32) -> String {
    if exit_code < 0x1_0000 {
        exit_code.to_string()
    } else {
        format!("{exit_code:#010x}")
    }
}

/// The event as it was received. Its layout is identified by provider, identifier and
/// version.
fn raw(header: &Header, data: &[u8]) -> String {
    let hex: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
    json!({ "event_id": header.id, "version": header.version, "data": hex }).to_string()
}
