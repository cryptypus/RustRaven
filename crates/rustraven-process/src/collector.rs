use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    time::Duration,
};

use rustraven_core::{EventKind, EventSource, NewEvent, ProcessKey, Severity, Timestamp, fields};
use rustraven_platform::{ImagePath, PlatformError};
use rustraven_telemetry::{Collector, CollectorError, CollectorInfo, Context};
use serde_json::{Map, Value};

use crate::{
    Parent, ProcessInfo, ProcessMonitor, ProcessSnapshot, add_start_details,
    start_details::{add_command_line_and_user, add_parent},
};

const ID: &str = "processes";
const STARTED: u32 = 1;
const ENDED: u32 = 2;
pub(crate) const INTERVAL: Duration = Duration::from_secs(2);

/// Reports processes that start and end, by comparing snapshots.
pub struct ProcessCollector;

/// What is reported again when the process ends, because Windows no longer knows it then.
struct Known {
    name: String,
    fields: Map<String, Value>,
}

impl Collector for ProcessCollector {
    fn id(&self) -> &'static str {
        ID
    }

    fn info(&self) -> CollectorInfo {
        CollectorInfo {
            name: "Processes".to_owned(),
            description: "Programs that start and end, checked every two seconds. A program \
                          that runs for less than that can be missed."
                .to_owned(),
            requirement: None,
            kinds: vec![EventKind::ProcessCreated, EventKind::ProcessTerminated],
        }
    }

    fn run(&self, context: &Context) -> Result<(), CollectorError> {
        let mut monitor = ProcessMonitor::default();
        let first = monitor.take().map_err(failed)?;
        let mut known: HashMap<_, _> = identified(&first)
            .map(|process| {
                let mut known = describe(process, &first);
                add_command_line_and_user(process.key, &mut known.fields);
                (process.key, known)
            })
            .collect();
        context.ready();
        while !context.wait(INTERVAL) {
            let snapshot = monitor.take().map_err(failed)?;
            for process in identified(&snapshot) {
                if let Entry::Vacant(entry) = known.entry(process.key) {
                    let mut description = describe(process, &snapshot);
                    add_start_details(process.key, &mut description.fields);
                    context.deliver(started(process, &description, snapshot.taken_at))?;
                    entry.insert(description);
                }
            }
            let running: HashSet<_> = identified(&snapshot).map(|p| p.key).collect();
            for (key, description) in known.extract_if(|key, _| !running.contains(key)) {
                context.deliver(ended(key, description, snapshot.taken_at))?;
            }
        }
        Ok(())
    }
}

pub(crate) fn failed(error: PlatformError) -> CollectorError {
    CollectorError::Failed(error.to_string())
}

/// Leaves out the idle process, which has no creation time and never ends.
fn identified(snapshot: &ProcessSnapshot) -> impl Iterator<Item = &ProcessInfo> {
    let mut processes = snapshot.processes.iter();
    std::iter::from_fn(move || processes.find(|p| p.key.created_filetime.is_some()))
}

/// Name, PID and path under the names that events use.
pub(crate) fn identity(process: &ProcessInfo) -> Map<String, Value> {
    let mut all = Map::new();
    all.insert(fields::PROCESS_PID.to_owned(), process.key.pid.into());
    all.insert(fields::PROCESS_NAME.to_owned(), process.name.clone().into());
    if let ImagePath::Known { path } = &process.path {
        all.insert(fields::PROCESS_PATH.to_owned(), path.clone().into());
    }
    all
}

/// Takes from the snapshot what it already has.
fn describe(process: &ProcessInfo, snapshot: &ProcessSnapshot) -> Known {
    let mut fields = identity(process);
    if let Parent::Ended { pid } = process.parent {
        fields.insert(fields::PARENT_PID.to_owned(), pid.into());
    }
    if let Parent::Running { key } = process.parent
        && let Some(parent) = snapshot.processes.iter().find(|p| p.key == key)
    {
        add_parent(key, &parent.name, &parent.path, &mut fields);
    }
    Known {
        name: process.name.clone(),
        fields,
    }
}

fn started(process: &ProcessInfo, known: &Known, seen_at: Timestamp) -> NewEvent {
    let parent = known
        .fields
        .get(fields::PARENT_NAME)
        .and_then(Value::as_str);
    let summary = match parent {
        Some(parent) => format!("{} was started by {parent}", known.name),
        None => format!("{} was started", known.name),
    };
    event(
        EventKind::ProcessCreated,
        process.key,
        process.created_at.unwrap_or(seen_at),
        summary,
        known.fields.clone(),
    )
}

/// The exact end is not known, only that it was since the previous snapshot.
fn ended(key: ProcessKey, known: Known, seen_at: Timestamp) -> NewEvent {
    let summary = format!("{} ended", known.name);
    event(
        EventKind::ProcessTerminated,
        key,
        seen_at,
        summary,
        known.fields,
    )
}

fn event(
    kind: EventKind,
    key: ProcessKey,
    occurred_at: Timestamp,
    summary: String,
    normalized: Map<String, Value>,
) -> NewEvent {
    let (event_id, action) = match kind {
        EventKind::ProcessTerminated => (ENDED, "process-end"),
        _ => (STARTED, "process-start"),
    };
    NewEvent {
        kind,
        severity: Severity::Info,
        source: EventSource {
            collector: ID.to_owned(),
            provider: "Process list".to_owned(),
            event_id,
        },
        occurred_at,
        process: Some(key),
        summary,
        normalized: Value::Object(normalized),
        raw: None,
        // The ETW collector uses the same key, so that one start is stored once.
        // Only processes with a creation time are reported, so this names one process.
        dedup_key: key
            .created_filetime
            .map(|created| format!("{action}:{}:{created}", key.pid)),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        process::{Child, Command, Stdio},
        time::Instant,
    };

    use rustraven_telemetry::collect_for_test;

    use super::*;

    /// Waits for input that never comes, so it runs until it is ended.
    fn waiting_program() -> Child {
        Command::new("cmd.exe")
            .args(["/d", "/q", "/k", "rem rustraven-test"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn a_program_is_reported_when_it_starts_and_ends() {
        let started = Instant::now();
        let child: RefCell<Option<Child>> = RefCell::new(None);
        let of_child = |events: &[NewEvent], kind| {
            let pid = child.borrow().as_ref().map(Child::id);
            events
                .iter()
                .filter(|e| e.kind == kind && e.process.map(|p| p.pid) == pid)
                .cloned()
                .collect::<Vec<_>>()
        };
        let (result, events) =
            collect_for_test(&ProcessCollector, Duration::from_secs(20), |events| {
                // The programs that already run must be known before another one starts.
                if child.borrow().is_none() && started.elapsed() > Duration::from_secs(2) {
                    *child.borrow_mut() = Some(waiting_program());
                }
                if !of_child(events, EventKind::ProcessCreated).is_empty() {
                    child.borrow_mut().as_mut().unwrap().kill().unwrap();
                }
                !of_child(events, EventKind::ProcessTerminated).is_empty()
            });
        let begun = of_child(&events, EventKind::ProcessCreated);
        let ended = of_child(&events, EventKind::ProcessTerminated);
        child.borrow_mut().as_mut().unwrap().wait().unwrap();
        assert_eq!(result, Ok(()));
        assert_eq!((begun.len(), ended.len()), (1, 1));

        let this = std::process::id();
        assert!(events.iter().all(|e| e.process.unwrap().pid != this));
        let fields = &begun[0].normalized;
        assert_eq!(fields[fields::PROCESS_NAME], "cmd.exe");
        assert_eq!(fields[fields::PARENT_PID], this);
        let text = |name: &str| fields[name].as_str().unwrap().to_lowercase();
        assert!(text(fields::PROCESS_PATH).ends_with(r"\system32\cmd.exe"));
        assert!(text(fields::PROCESS_COMMAND_LINE).contains("rustraven-test"));
        assert!(text(fields::PROCESS_USER).contains('\\'));
        let own_path = std::env::current_exe().unwrap().display().to_string();
        assert_eq!(text(fields::PARENT_PATH), own_path.to_lowercase());
        assert!(!text(fields::PARENT_FILETIME).is_empty());
        assert_eq!(&ended[0].normalized, fields);
        assert_eq!(begun[0].process, ended[0].process);
        assert!(ended[0].occurred_at > begun[0].occurred_at);
        let key = begun[0].process.unwrap();
        let identity = format!("{}:{}", key.pid, key.created_filetime.unwrap());
        let dedup_key = |event: &NewEvent| event.dedup_key.clone().unwrap();
        assert_eq!(dedup_key(&begun[0]), format!("process-start:{identity}"));
        assert_eq!(dedup_key(&ended[0]), format!("process-end:{identity}"));
    }
}
