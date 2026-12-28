use std::time::{Duration, Instant};

use rustraven_core::{EventKind, EventSource, NewEvent, Severity, Timestamp, fields};
use rustraven_platform::{RegistryError as ReadError, RegistryWatch};
use rustraven_telemetry::{Collector, CollectorError, CollectorInfo, Context};
use serde_json::{Map, Value};

use crate::{Change, ChangeKind, Snapshot, diff, location::Location, snapshot::read};

const ID: &str = "registry";
const CHANGED: u32 = 1;
/// How long a stop request can go unnoticed.
const WAIT: Duration = Duration::from_millis(500);
/// Programs often change several values at once.
const SETTLE: Duration = Duration::from_millis(250);
/// How often to look for watched keys that did not exist before.
const REVISIT: Duration = Duration::from_secs(5);

/// Reports changes below the given keys, such as `HKLM\SOFTWARE\Example`.
pub struct RegistryCollector {
    keys: Vec<String>,
}

impl RegistryCollector {
    pub fn new(keys: Vec<String>) -> Self {
        Self { keys }
    }
}

struct Watched {
    key: Location,
    /// The key and its copy for 32-bit programs, each with its watch while it exists.
    places: Vec<(Location, Option<RegistryWatch>)>,
    last: Snapshot,
}

impl Collector for RegistryCollector {
    fn id(&self) -> &'static str {
        ID
    }

    fn info(&self) -> CollectorInfo {
        CollectorInfo {
            name: "Registry".to_owned(),
            description: "Changes to the registry keys chosen in the settings. Windows does \
                          not say which program made them. Changes made while RustRaven is \
                          closed are not seen."
                .to_owned(),
            requirement: None,
            kinds: vec![EventKind::RegistryChanged],
        }
    }

    fn run(&self, context: &Context) -> Result<(), CollectorError> {
        let mut watched = self.start(context)?;
        context.ready();
        let mut visited = Instant::now();
        while !context.stopped() {
            let mut changed = wait(&mut watched, context)?;
            if visited.elapsed() >= REVISIT {
                visited = Instant::now();
                for (index, entry) in watched.iter_mut().enumerate() {
                    if entry.revisit(context) && !changed.contains(&index) {
                        changed.push(index);
                    }
                }
            }
            if !changed.is_empty() {
                context.wait(SETTLE);
            }
            for index in changed {
                let entry = &mut watched[index];
                let now = read(&entry.locations());
                for change in diff(&entry.last, &now) {
                    context.deliver(event(change, now.taken_at))?;
                }
                entry.last = now;
            }
        }
        Ok(())
    }
}

impl RegistryCollector {
    fn start(&self, context: &Context) -> Result<Vec<Watched>, CollectorError> {
        let mut watched: Vec<Watched> = Vec::new();
        for key in &self.keys {
            let location = match Location::parse(key) {
                Ok(location) => location,
                Err(error) => {
                    context.problem(error.to_string());
                    continue;
                }
            };
            if watched
                .iter()
                .any(|w| w.key.shown().eq_ignore_ascii_case(&location.shown()))
            {
                continue;
            }
            // Each entry can need two watches.
            if (watched.len() + 1) * 2 > RegistryWatch::CAPACITY {
                context.problem(format!("{key} is not watched: there are too many keys"));
                continue;
            }
            let mut entry = Watched {
                key: location,
                places: Vec::new(),
                last: read(&[]),
            };
            entry.revisit(context);
            // Read after the watch has started, so that nothing is missed in between.
            entry.last = read(&entry.locations());
            if entry.last.truncated {
                context.problem(format!("{key} is too large to be watched completely"));
            }
            watched.push(entry);
        }
        if watched.is_empty() {
            return Err(CollectorError::Unavailable(
                "No registry keys are being watched".to_owned(),
            ));
        }
        Ok(watched)
    }
}

impl Watched {
    fn locations(&self) -> Vec<Location> {
        self.places.iter().map(|(place, _)| place.clone()).collect()
    }

    /// Watches places that exist now and did not before. Returns whether there were any.
    fn revisit(&mut self, context: &Context) -> bool {
        for place in self.key.clone().with_32_bit_copy() {
            if !self.places.iter().any(|(known, _)| *known == place) {
                self.places.push((place, None));
            }
        }
        let first = self.last.key.is_empty();
        let mut found = false;
        for (place, watch) in self.places.iter_mut().filter(|(_, watch)| watch.is_none()) {
            match place.open().and_then(RegistryWatch::new) {
                Ok(started) => {
                    *watch = Some(started);
                    found = true;
                }
                Err(ReadError::Missing) => {}
                Err(error) if first => context.problem(format!("{}: {error}", place.shown())),
                Err(_) => {}
            }
        }
        found
    }
}

/// Indexes of the entries that changed.
fn wait(watched: &mut [Watched], context: &Context) -> Result<Vec<usize>, CollectorError> {
    let mut owners = Vec::new();
    let mut watches = Vec::new();
    for (index, entry) in watched.iter().enumerate() {
        for (place, (_, watch)) in entry.places.iter().enumerate() {
            if let Some(watch) = watch {
                owners.push((index, place));
                watches.push(watch);
            }
        }
    }
    if watches.is_empty() {
        context.wait(WAIT);
        return Ok(Vec::new());
    }
    let signalled = RegistryWatch::wait(&watches, WAIT)
        .map_err(|error| CollectorError::Failed(error.to_string()))?;
    let mut changed = Vec::new();
    for (index, place) in signalled.into_iter().map(|signal| owners[signal]) {
        let (location, watch) = &mut watched[index].places[place];
        match watch.as_ref().map(RegistryWatch::arm) {
            Some(Ok(())) | None => {}
            Some(Err(error)) => {
                // `revisit` watches the key again when it is back.
                if error != ReadError::Missing {
                    context.problem(format!("{}: {error}", location.shown()));
                }
                *watch = None;
            }
        }
        if !changed.contains(&index) {
            changed.push(index);
        }
    }
    Ok(changed)
}

fn event(change: Change, seen_at: Timestamp) -> NewEvent {
    let action = match change.change {
        ChangeKind::Created => "created",
        ChangeKind::Modified => "modified",
        ChangeKind::Deleted => "deleted",
    };
    let subject = match change.value.as_deref() {
        None => format!("Registry key {}", change.key),
        Some("") => format!("Default value of {}", change.key),
        Some(value) => format!("Registry value {value} in {}", change.key),
    };
    let known = [
        (fields::REGISTRY_KEY, Some(change.key)),
        (fields::REGISTRY_VALUE, change.value),
        (fields::REGISTRY_CHANGE, Some(action.to_owned())),
        (fields::REGISTRY_OLD, change.old),
        (fields::REGISTRY_NEW, change.new),
    ];
    let normalized: Map<_, _> = known
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_owned(), Value::from(value?))))
        .collect();
    NewEvent {
        kind: EventKind::RegistryChanged,
        severity: Severity::Info,
        source: EventSource {
            collector: ID.to_owned(),
            provider: "Registry".to_owned(),
            event_id: CHANGED,
        },
        occurred_at: seen_at,
        process: None,
        summary: format!("{subject} was {action}"),
        normalized: Value::Object(normalized),
        raw: None,
        dedup_key: None,
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, process::Command};

    use rustraven_telemetry::collect_for_test;

    use super::*;

    /// A key below `HKCU\Software` that is deleted at the end of the test.
    struct TestKey(String);

    impl TestKey {
        fn new() -> Self {
            Self(format!(
                r"HKCU\Software\RustRaven-Test-{}",
                std::process::id()
            ))
        }

        fn reg(&self, arguments: &[&str]) {
            let output = Command::new("reg.exe")
                .arg(arguments[0])
                .arg(&self.0)
                .args(&arguments[1..])
                .arg("/f")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            // The test deletes the key itself, unless it failed before that.
            let _ = Command::new("reg.exe")
                .args(["delete", &self.0, "/f"])
                .output();
        }
    }

    #[test]
    fn changes_are_reported_even_for_a_key_that_did_not_exist() {
        let key = TestKey::new();
        let collector = RegistryCollector::new(vec![key.0.clone()]);
        let step = Cell::new(0);
        let started = Instant::now();
        let (result, events) = collect_for_test(&collector, Duration::from_secs(30), |events| {
            let next = match (step.get(), events.len()) {
                (0, _) if started.elapsed() > Duration::from_secs(1) => {
                    key.reg(&["add", "/v", "Name", "/d", "one"]);
                    true
                }
                (1, 2) => {
                    key.reg(&["add", "/v", "Name", "/d", "two"]);
                    true
                }
                (2, 3) => {
                    key.reg(&["delete"]);
                    true
                }
                _ => false,
            };
            step.set(step.get() + u32::from(next));
            events.len() >= 5
        });
        assert_eq!(result, Ok(()));
        let shown = key.0.replace("HKCU", "HKEY_CURRENT_USER");
        let text = |event: &NewEvent, name| {
            let value = event.normalized.get(name).and_then(Value::as_str);
            value.unwrap_or("-").to_owned()
        };
        let found: Vec<_> = events
            .iter()
            .map(|event| {
                assert_eq!(text(event, fields::REGISTRY_KEY), shown);
                [
                    fields::REGISTRY_VALUE,
                    fields::REGISTRY_CHANGE,
                    fields::REGISTRY_OLD,
                    fields::REGISTRY_NEW,
                ]
                .map(|name| text(event, name))
                .join(" ")
            })
            .collect();
        assert_eq!(
            found,
            [
                "- created - -",
                "Name created - one",
                "Name modified one two",
                "Name deleted two -",
                "- deleted - -"
            ]
        );
    }

    #[test]
    fn nothing_to_watch_is_unavailable() {
        for keys in [vec![], vec![r"C:\not\a\key".to_owned()]] {
            let collector = RegistryCollector::new(keys);
            let (result, _) = collect_for_test(&collector, Duration::from_secs(5), |_| false);
            assert!(matches!(result, Err(CollectorError::Unavailable(_))));
        }
    }
}
