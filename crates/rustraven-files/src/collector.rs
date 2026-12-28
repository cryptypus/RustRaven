use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use rustraven_core::{EventKind, EventSource, NewEvent, Severity, Timestamp, fields};
use rustraven_platform::{FolderChange, FolderEvent, FolderWatcher};
use rustraven_telemetry::{Collector, CollectorError, CollectorInfo, Context};
use serde_json::{Map, Value};

use crate::checked;

const ID: &str = "files";
const CHANGED: u32 = 1;
/// How long a stop request can go unnoticed.
const WAIT: Duration = Duration::from_millis(250);
/// Repeated modifications of one file within this time become one event.
const COALESCE: Duration = Duration::from_secs(2);
/// How often to look for folders that could not be watched.
const RETRY: Duration = Duration::from_secs(30);
const MAX_PENDING: usize = 10_000;

/// Reports files that are created, modified, deleted or renamed in folders and their
/// subfolders.
pub struct FileCollector {
    folders: Vec<String>,
}

impl FileCollector {
    pub fn new(folders: Vec<String>) -> Self {
        Self { folders }
    }
}

struct Modified {
    first: Instant,
    last_at: Timestamp,
}

impl Collector for FileCollector {
    fn id(&self) -> &'static str {
        ID
    }

    fn info(&self) -> CollectorInfo {
        CollectorInfo {
            name: "Files".to_owned(),
            description: "Files that are created, modified, deleted or renamed in the folders \
                          chosen in the settings. Windows does not say which program did it."
                .to_owned(),
            requirement: None,
            kinds: vec![EventKind::FileChanged],
        }
    }

    fn run(&self, context: &Context) -> Result<(), CollectorError> {
        if self.folders.is_empty() {
            return Err(CollectorError::Unavailable(
                "No folders are being watched".to_owned(),
            ));
        }
        let mut watcher = FolderWatcher::default();
        let mut waiting: Vec<PathBuf> = self.folders.iter().map(PathBuf::from).collect();
        waiting.sort();
        waiting.dedup();
        waiting.retain(|folder| {
            let result = add(&mut watcher, folder);
            if let Err(error) = &result {
                context.problem(format!("{} is not watched: {error}", folder.display()));
            }
            result.is_err()
        });
        context.ready();
        let mut tried = Instant::now();
        let mut pending: HashMap<PathBuf, Modified> = HashMap::new();
        while !context.stopped() {
            let events = if watcher.is_empty() {
                context.wait(WAIT);
                Vec::new()
            } else {
                watcher
                    .wait(WAIT)
                    .map_err(|error| CollectorError::Failed(error.to_string()))?
            };
            for event in events {
                if let Some(folder) = handle(event, &mut pending, context)? {
                    waiting.push(folder);
                }
            }
            let all = pending.len() > MAX_PENDING;
            deliver_modified(&mut pending, context, |m| {
                all || m.first.elapsed() >= COALESCE
            })?;
            if tried.elapsed() >= RETRY {
                tried = Instant::now();
                waiting.retain(|folder| add(&mut watcher, folder).is_err());
            }
        }
        deliver_modified(&mut pending, context, |_| true)
    }
}

fn add(watcher: &mut FolderWatcher, folder: &Path) -> io::Result<()> {
    let folder = checked(folder).map_err(io::Error::other)?;
    watcher.add(folder)
}

/// Returns a folder that is no longer watched.
fn handle(
    event: FolderEvent,
    pending: &mut HashMap<PathBuf, Modified>,
    context: &Context,
) -> Result<Option<PathBuf>, CollectorError> {
    let now = Timestamp::now();
    match event {
        FolderEvent::Changed {
            path,
            change: FolderChange::Modified,
        } => {
            let entry = pending.entry(path).or_insert_with(|| Modified {
                first: Instant::now(),
                last_at: now,
            });
            entry.last_at = now;
        }
        FolderEvent::Changed { path, change } => {
            // What happened to the file before must be reported before.
            let before = match &change {
                FolderChange::Renamed { from } => from,
                _ => &path,
            };
            if let Some(modified) = pending.remove(before) {
                let event = file_event(before, &FolderChange::Modified, modified.last_at);
                context.deliver(event)?;
            }
            context.deliver(file_event(&path, &change, now))?;
        }
        FolderEvent::Overflow { folder } => {
            // Windows does not say how many changes were lost, only that there were some.
            context.lost(1);
            context.problem(format!(
                "More changed in {} than Windows could report, so some changes are missing",
                folder.display()
            ));
        }
        FolderEvent::Ended { folder, reason } => {
            context.problem(format!(
                "{} is no longer watched: {reason}",
                folder.display()
            ));
            return Ok(Some(folder));
        }
    }
    Ok(None)
}

fn deliver_modified(
    pending: &mut HashMap<PathBuf, Modified>,
    context: &Context,
    due: impl Fn(&Modified) -> bool,
) -> Result<(), CollectorError> {
    for (path, modified) in pending.extract_if(|_, modified| due(modified)) {
        // A folder counts as modified whenever something in it changes.
        if !path.is_dir() {
            context.deliver(file_event(&path, &FolderChange::Modified, modified.last_at))?;
        }
    }
    Ok(())
}

fn file_event(path: &Path, change: &FolderChange, at: Timestamp) -> NewEvent {
    let action = match change {
        FolderChange::Created => "created",
        FolderChange::Modified => "modified",
        FolderChange::Deleted => "deleted",
        FolderChange::Renamed { .. } => "renamed",
    };
    let shown = path.display().to_string();
    let mut summary = format!("{shown} was {action}");
    let mut all = Map::new();
    if let Some(name) = path.file_name() {
        let name = name.to_string_lossy().into_owned();
        all.insert(fields::FILE_NAME.to_owned(), name.into());
    }
    if let FolderChange::Renamed { from } = change {
        let from = from.display().to_string();
        summary = format!("{from} was renamed to {shown}");
        all.insert(fields::FILE_OLD_PATH.to_owned(), from.into());
    }
    all.insert(fields::FILE_PATH.to_owned(), shown.into());
    all.insert(fields::FILE_CHANGE.to_owned(), action.into());
    NewEvent {
        kind: EventKind::FileChanged,
        severity: Severity::Info,
        source: EventSource {
            collector: ID.to_owned(),
            provider: "File system".to_owned(),
            event_id: CHANGED,
        },
        occurred_at: at,
        process: None,
        summary,
        normalized: Value::Object(all),
        raw: None,
        dedup_key: None,
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fs};

    use rustraven_telemetry::collect_for_test;

    use super::*;

    #[test]
    fn changes_in_subfolders_are_reported_in_order() {
        let folder = tempfile::tempdir().unwrap();
        let inner = folder.path().join("inner");
        fs::create_dir(&inner).unwrap();
        let (first, second) = (inner.join("a.txt"), inner.join("b.txt"));
        let missing = folder.path().join("missing").display().to_string();
        let collector = FileCollector::new(vec![folder.path().display().to_string(), missing]);
        let done = Cell::new(false);
        let started = Instant::now();
        let last = |events: &[NewEvent]| {
            events
                .iter()
                .any(|e| e.normalized[fields::FILE_CHANGE] == "deleted")
        };
        let (result, events) = collect_for_test(&collector, Duration::from_secs(20), |events| {
            if !done.get() && started.elapsed() > Duration::from_millis(500) {
                done.set(true);
                for text in ["1", "2", "3"] {
                    fs::write(&first, text).unwrap();
                }
                fs::rename(&first, &second).unwrap();
                fs::remove_file(&second).unwrap();
            }
            last(events)
        });
        assert_eq!(result, Ok(()));
        let changes: Vec<_> = events
            .iter()
            .map(|e| e.normalized[fields::FILE_CHANGE].as_str().unwrap())
            .collect();
        assert_eq!(changes, ["created", "modified", "renamed", "deleted"]);
        let renamed = &events[2].normalized;
        assert_eq!(renamed[fields::FILE_OLD_PATH], first.display().to_string());
        assert_eq!(renamed[fields::FILE_PATH], second.display().to_string());
    }

    #[test]
    fn it_stops_quickly_and_needs_folders() {
        let folder = tempfile::tempdir().unwrap();
        let collector = FileCollector::new(vec![folder.path().display().to_string()]);
        let started = Instant::now();
        let (result, _) = collect_for_test(&collector, Duration::from_millis(200), |_| false);
        assert_eq!(result, Ok(()));
        assert!(started.elapsed() < Duration::from_secs(1));
        let (result, _) = collect_for_test(&FileCollector::new(vec![]), WAIT, |_| false);
        assert!(matches!(result, Err(CollectorError::Unavailable(_))));
    }
}
