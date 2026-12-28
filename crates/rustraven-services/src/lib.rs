//! Windows service inventory and change collector.

use std::{collections::BTreeMap, time::Duration};

use rustraven_core::{EventKind, EventSource, NewEvent, Severity, Timestamp, fields};
use rustraven_telemetry::{Collector, CollectorError, CollectorInfo, Context};
use serde_json::{Map, Value};

pub use rustraven_platform::{ServiceInfo, ServiceKind, ServiceState, StartType, services};

const ID: &str = "services";
const CHANGED: u32 = 1;
const INTERVAL: Duration = Duration::from_secs(5);

/// Reports services and drivers that are added, removed or changed, by comparing lists.
pub struct ServiceCollector;

/// By lower-case name, because Windows ignores case.
type Inventory = BTreeMap<String, ServiceInfo>;

impl Collector for ServiceCollector {
    fn id(&self) -> &'static str {
        ID
    }

    fn info(&self) -> CollectorInfo {
        CollectorInfo {
            name: "Services".to_owned(),
            description: "Services and drivers that are added, removed, started, stopped or \
                          set up differently, checked every five seconds. Changes that are \
                          undone within that time can be missed."
                .to_owned(),
            requirement: None,
            kinds: vec![EventKind::ServiceChanged],
        }
    }

    fn run(&self, context: &Context) -> Result<(), CollectorError> {
        let mut before = inventory()?;
        context.ready();
        while !context.wait(INTERVAL) {
            let now = inventory()?;
            let seen_at = Timestamp::now();
            for (service, change, summary) in compare(&before, &now) {
                context.deliver(event(service, change, summary, seen_at))?;
            }
            before = now;
        }
        Ok(())
    }
}

fn inventory() -> Result<Inventory, CollectorError> {
    let all = services().map_err(|error| CollectorError::Failed(error.to_string()))?;
    Ok(all
        .into_iter()
        .map(|s| (s.name.to_lowercase(), s))
        .collect())
}

/// Each changed service with the kind of change and a sentence about it. A setting counts
/// only if Windows gave it both times.
fn compare<'a>(
    before: &'a Inventory,
    now: &'a Inventory,
) -> Vec<(&'a ServiceInfo, &'static str, String)> {
    let mut changes = Vec::new();
    for (key, service) in now {
        let shown = &service.display_name;
        let Some(old) = before.get(key) else {
            changes.push((service, "created", format!("{shown} was added")));
            continue;
        };
        if old.state != service.state {
            let state = state(service.state);
            changes.push((service, "state", format!("{shown} is now {state}")));
        }
        if let (Some(from), Some(to)) = (old.start.known(), service.start.known())
            && from != to
        {
            let (from, to) = (start(*from), start(*to));
            let summary = format!("{shown} changed its start type from {from} to {to}");
            changes.push((service, "start", summary));
        }
        if let (Some(from), Some(to)) = (old.command.known(), service.command.known())
            && from != to
        {
            let summary = format!("{shown} now runs a different program or arguments");
            changes.push((service, "path", summary));
        }
    }
    for (key, service) in before {
        if !now.contains_key(key) {
            let summary = format!("{} was removed", service.display_name);
            changes.push((service, "deleted", summary));
        }
    }
    changes
}

fn state(state: ServiceState) -> &'static str {
    match state {
        ServiceState::Running => "running",
        ServiceState::Stopped => "stopped",
        ServiceState::Paused => "paused",
        ServiceState::Changing => "changing",
    }
}

fn start(start: StartType) -> &'static str {
    match start {
        StartType::Automatic | StartType::AutomaticDelayed => "automatic",
        StartType::Manual => "manual",
        StartType::Disabled => "disabled",
        StartType::Boot => "boot",
        StartType::System => "system",
    }
}

fn event(service: &ServiceInfo, change: &str, summary: String, seen_at: Timestamp) -> NewEvent {
    let mut all = Map::new();
    let mut set = |name: &str, value: &str| {
        all.insert(name.to_owned(), Value::from(value));
    };
    set(fields::SERVICE_NAME, &service.name);
    set(fields::SERVICE_DISPLAY_NAME, &service.display_name);
    set(fields::SERVICE_CHANGE, change);
    if change != "deleted" {
        set(fields::SERVICE_STATE, state(service.state));
    }
    if let Some(kind) = service.start.known() {
        set(fields::SERVICE_START, start(*kind));
    }
    if let Some(Some(command)) = service.command.known() {
        set(fields::SERVICE_PATH, command);
    }
    NewEvent {
        kind: EventKind::ServiceChanged,
        severity: Severity::Info,
        source: EventSource {
            collector: ID.to_owned(),
            provider: "Service Control Manager".to_owned(),
            event_id: CHANGED,
        },
        occurred_at: seen_at,
        process: None,
        summary,
        normalized: Value::Object(all),
        raw: None,
        dedup_key: None,
    }
}

#[cfg(test)]
mod tests {
    use rustraven_platform::Detail;
    use rustraven_telemetry::collect_for_test;

    use super::*;

    #[test]
    fn every_kind_of_change_is_found() {
        let before = inventory().unwrap();
        assert!(compare(&before, &before).is_empty());
        let mut now = before.clone();
        let removed = now.remove("ntfs").unwrap();
        let service = now.get_mut("rpcss").unwrap();
        service.state = ServiceState::Paused;
        service.start = Detail::Known {
            value: StartType::Disabled,
        };
        service.command = Detail::AccessDenied;
        let mut added = removed.clone();
        added.name = "New".to_owned();
        now.insert("new".to_owned(), added);
        let mut found: Vec<_> = compare(&before, &now)
            .into_iter()
            .map(|(service, change, _)| (service.name.to_lowercase(), change))
            .collect();
        found.sort();
        let expected = [
            ("new", "created"),
            ("ntfs", "deleted"),
            ("rpcss", "start"),
            ("rpcss", "state"),
        ];
        assert_eq!(
            found,
            expected.map(|(name, change)| (name.to_owned(), change))
        );
    }

    #[test]
    fn collection_runs_and_stops_quickly() {
        let started = std::time::Instant::now();
        let (result, _) = collect_for_test(&ServiceCollector, Duration::from_secs(6), |_| false);
        assert_eq!(result, Ok(()));
        assert!(started.elapsed() < Duration::from_secs(8));
    }
}
