//! What well-known records mean.
//!
//! Every record keeps its own fields under `data.`. For the ones listed here, the same
//! facts are also given the names that all collectors share.

use std::net::IpAddr;

use rustraven_core::{EventKind, ProcessKey, Severity, fields as f};
use serde_json::{Map, Value};

use crate::record::Record;

const SECURITY: &str = "Microsoft-Windows-Security-Auditing";
const SERVICES: &str = "Service Control Manager";
const SYSMON: &str = "Microsoft-Windows-Sysmon";

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Meaning {
    pub(crate) kind: EventKind,
    pub(crate) process: Option<ProcessKey>,
    pub(crate) fields: Map<String, Value>,
}

/// How a program rates its own message. That is not a sign of an attack: a printer that is
/// offline is an "Error". So even the highest level stays at the lowest rating, and only
/// detection rules give a higher one.
pub(crate) fn severity(level: u8) -> Severity {
    match level {
        1 | 2 => Severity::Low,
        _ => Severity::Info,
    }
}

pub(crate) fn interpret(record: &Record) -> Meaning {
    let mut fields = Fields {
        record,
        map: Map::new(),
    };
    fields.text(f::LOG_CHANNEL, Some(&record.channel));
    fields.text(f::LOG_COMPUTER, Some(&record.computer));
    fields.text(f::USER_SID, record.user_sid.as_deref());
    for (name, value) in &record.data {
        let name = format!("{}{name}", f::DATA_PREFIX);
        fields.map.insert(name, value.clone().into());
    }
    let kind = match (record.provider.as_str(), record.event_id) {
        (SECURITY, 4688) => fields.audited_start(),
        (SECURITY, 4689) => fields.audited_end(),
        (SERVICES, 7045) => fields.service_installed(),
        (SERVICES, 7040) => fields.service_start_changed(),
        (SYSMON, id) => fields.sysmon(id),
        _ => None,
    };
    let kind = kind.unwrap_or(EventKind::LogRecord);
    if kind == EventKind::LogRecord {
        fields.number(f::PROCESS_PID, record.pid.map(u64::from));
    }
    let pid = fields.map.get(f::PROCESS_PID).and_then(Value::as_u64);
    Meaning {
        kind,
        // Records give a start time that is rounded or none, so the PID alone is all that
        // can be said about which process it was.
        process: pid
            .and_then(|pid| u32::try_from(pid).ok())
            .map(|pid| ProcessKey {
                pid,
                created_filetime: None,
            }),
        fields: fields.map,
    }
}

struct Fields<'a> {
    record: &'a Record,
    map: Map<String, Value>,
}

impl Fields<'_> {
    fn text(&mut self, name: &str, value: Option<&str>) {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            self.map.insert(name.to_owned(), value.into());
        }
    }

    fn number(&mut self, name: &str, value: Option<u64>) {
        if let Some(value) = value {
            self.map.insert(name.to_owned(), value.into());
        }
    }

    /// Copies a field of the record.
    fn copy(&mut self, name: &str, from: &str) {
        self.text(name, self.record.get(from));
    }

    fn copy_number(&mut self, name: &str, from: &str) {
        self.number(name, self.record.get(from).and_then(number));
    }

    fn path(&mut self, path_name: &str, name: &str, from: &str) {
        let path = self.record.get(from);
        self.text(path_name, path);
        self.text(name, path.map(file_name));
    }

    fn user(&mut self, name: &str, domain: &str) {
        let Some(user) = self.record.get(name) else {
            return;
        };
        let user = match self.record.get(domain) {
            Some(domain) => format!(r"{domain}\{user}"),
            None => user.to_owned(),
        };
        self.text(f::PROCESS_USER, Some(&user));
    }

    fn audited_start(&mut self) -> Option<EventKind> {
        self.copy_number(f::PROCESS_PID, "NewProcessId");
        self.path(f::PROCESS_PATH, f::PROCESS_NAME, "NewProcessName");
        self.copy(f::PROCESS_COMMAND_LINE, "CommandLine");
        self.copy_number(f::PARENT_PID, "ProcessId");
        self.path(f::PARENT_PATH, f::PARENT_NAME, "ParentProcessName");
        // The target is only named when the process runs as somebody else than its creator.
        if self.record.get("TargetUserName").is_some() {
            self.user("TargetUserName", "TargetDomainName");
        } else {
            self.user("SubjectUserName", "SubjectDomainName");
        }
        Some(EventKind::ProcessCreated)
    }

    fn audited_end(&mut self) -> Option<EventKind> {
        self.copy_number(f::PROCESS_PID, "ProcessId");
        self.path(f::PROCESS_PATH, f::PROCESS_NAME, "ProcessName");
        self.copy_number(f::PROCESS_EXIT_CODE, "Status");
        self.user("SubjectUserName", "SubjectDomainName");
        Some(EventKind::ProcessTerminated)
    }

    fn service_installed(&mut self) -> Option<EventKind> {
        self.copy(f::SERVICE_NAME, "ServiceName");
        self.copy(f::SERVICE_PATH, "ImagePath");
        let start = self.record.get("StartType").and_then(start_type);
        self.text(f::SERVICE_START, start);
        self.text(f::SERVICE_CHANGE, Some("created"));
        Some(EventKind::ServiceChanged)
    }

    fn service_start_changed(&mut self) -> Option<EventKind> {
        self.copy(f::SERVICE_DISPLAY_NAME, "param1");
        self.copy(f::SERVICE_NAME, "param4");
        let start = self.record.get("param3").and_then(start_type);
        self.text(f::SERVICE_START, start);
        self.text(f::SERVICE_CHANGE, Some("start"));
        Some(EventKind::ServiceChanged)
    }

    fn sysmon(&mut self, id: u32) -> Option<EventKind> {
        let kind = match id {
            1 => EventKind::ProcessCreated,
            3 => EventKind::NetworkConnection,
            5 => EventKind::ProcessTerminated,
            7 => EventKind::ImageLoaded,
            11 => EventKind::FileChanged,
            12..=14 => EventKind::RegistryChanged,
            22 => EventKind::DnsQuery,
            _ => return None,
        };
        self.copy_number(f::PROCESS_PID, "ProcessId");
        self.path(f::PROCESS_PATH, f::PROCESS_NAME, "Image");
        self.copy(f::PROCESS_USER, "User");
        match id {
            1 => {
                self.copy(f::PROCESS_COMMAND_LINE, "CommandLine");
                self.copy_number(f::PARENT_PID, "ParentProcessId");
                self.path(f::PARENT_PATH, f::PARENT_NAME, "ParentImage");
                self.sha256();
            }
            3 => self.connection(),
            7 => {
                self.path(f::FILE_PATH, f::FILE_NAME, "ImageLoaded");
                self.sha256();
                self.signature();
            }
            11 => {
                self.path(f::FILE_PATH, f::FILE_NAME, "TargetFilename");
                self.text(f::FILE_CHANGE, Some("created"));
            }
            12..=14 => self.registry(),
            22 => self.dns(),
            _ => {}
        }
        Some(kind)
    }

    /// Hashes are written as `MD5=...,SHA256=...`.
    fn sha256(&mut self) {
        let hashes = self.record.get("Hashes").unwrap_or_default();
        let hash = hashes
            .split(',')
            .find_map(|hash| hash.trim().strip_prefix("SHA256="));
        self.text(f::FILE_SHA256, hash.map(str::to_lowercase).as_deref());
    }

    fn signature(&mut self) {
        if let Some(signed) = self.record.get("Signed") {
            let valid = self.record.get("SignatureStatus") == Some("Valid");
            let verified = signed.eq_ignore_ascii_case("true") && valid;
            self.map.insert(f::FILE_SIGNED.to_owned(), verified.into());
        }
        self.copy(f::FILE_SIGNER, "Signature");
    }

    /// Sysmon's source is whoever opened the connection, which is the other computer when
    /// the process did not initiate it.
    fn connection(&mut self) {
        let initiated = self.record.get("Initiated") != Some("false");
        let (local, remote) = if initiated {
            ("Source", "Destination")
        } else {
            ("Destination", "Source")
        };
        self.copy(f::NETWORK_PROTOCOL, "Protocol");
        self.copy(f::LOCAL_ADDRESS, &format!("{local}Ip"));
        self.copy_number(f::LOCAL_PORT, &format!("{local}Port"));
        self.copy(f::REMOTE_ADDRESS, &format!("{remote}Ip"));
        self.copy_number(f::REMOTE_PORT, &format!("{remote}Port"));
    }

    fn dns(&mut self) {
        self.copy(f::DNS_NAME, "QueryName");
        let addresses: Vec<String> = self
            .record
            .get("QueryResults")
            .unwrap_or_default()
            .split(';')
            .filter_map(|part| part.trim().parse::<IpAddr>().ok())
            .map(|address| address.to_canonical().to_string())
            .collect();
        self.text(f::DNS_ADDRESSES, Some(&addresses.join(", ")));
    }

    fn registry(&mut self) {
        let Some(target) = self.record.get("TargetObject").map(full_key) else {
            return;
        };
        let action = self.record.get("EventType").unwrap_or_default();
        let is_value = action.ends_with("Value");
        let (key, value) = match target.rsplit_once('\\') {
            Some((key, value)) if is_value => (key, Some(value)),
            _ => (target.as_str(), None),
        };
        self.text(f::REGISTRY_KEY, Some(key));
        if let Some(value) = value {
            let value = if value == "(Default)" { "" } else { value };
            self.map.insert(f::REGISTRY_VALUE.to_owned(), value.into());
        }
        let change = match action {
            "CreateKey" | "CreateValue" => Some("created"),
            "DeleteKey" | "DeleteValue" => Some("deleted"),
            "SetValue" | "RenameKey" | "RenameValue" => Some("modified"),
            _ => None,
        };
        self.text(f::REGISTRY_CHANGE, change);
        self.copy(f::REGISTRY_NEW, "Details");
    }
}

/// Decimal, or hexadecimal with `0x` as in the security log.
fn number(text: &str) -> Option<u64> {
    match text.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// Windows writes these texts in its own language. Others are left to the message and the
/// record's own fields.
fn start_type(text: &str) -> Option<&'static str> {
    match text.to_ascii_lowercase().as_str() {
        "auto start" | "automatic" => Some("automatic"),
        "demand start" | "manual" => Some("manual"),
        "disabled" => Some("disabled"),
        "boot start" => Some("boot"),
        "system start" => Some("system"),
        _ => None,
    }
}

/// Sysmon shortens the names of hives.
fn full_key(target: &str) -> String {
    let (hive, rest) = target.split_once('\\').unwrap_or((target, ""));
    let hive = match hive {
        "HKLM" => "HKEY_LOCAL_MACHINE",
        "HKU" => "HKEY_USERS",
        "HKCU" => "HKEY_CURRENT_USER",
        "HKCR" => "HKEY_CLASSES_ROOT",
        other => other,
    };
    if rest.is_empty() {
        hive.to_owned()
    } else {
        format!(r"{hive}\{rest}")
    }
}

#[cfg(test)]
mod tests;
