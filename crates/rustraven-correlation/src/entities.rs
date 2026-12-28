use std::net::IpAddr;

use rustraven_core::{EntityKind, EntityRef, ProcessKey, StoredEvent, fields};
use serde_json::Value;

/// Everything the event names, starting with its process. Each entity appears once.
pub fn entities(event: &StoredEvent) -> Vec<EntityRef> {
    let mut found: Vec<EntityRef> = Vec::new();
    let mut add = |entity: Option<EntityRef>| {
        if let Some(entity) = entity
            && !found
                .iter()
                .any(|e| (e.kind, &e.id) == (entity.kind, &entity.id))
        {
            found.push(entity);
        }
    };
    add(process(event));
    add(parent(event));
    add(file(event, fields::FILE_PATH));
    add(file(event, fields::FILE_OLD_PATH));
    add(file(event, fields::PROCESS_PATH));
    add(remote_address(event));
    add(domain(event));
    resolved_addresses(event)
        .into_iter()
        .for_each(|a| add(Some(a)));
    add(named(event, fields::REGISTRY_KEY, EntityKind::RegistryKey));
    add(named(event, fields::SERVICE_NAME, EntityKind::Service));
    add(user(event, fields::PROCESS_USER));
    add(user(event, fields::USER_NAME));
    found
}

/// The process the event is about.
pub fn process(event: &StoredEvent) -> Option<EntityRef> {
    let key = event.process?;
    Some(instance(
        event,
        key,
        text(event, fields::PROCESS_NAME)
            .or_else(|| text(event, fields::PROCESS_PATH).and_then(file_name)),
    ))
}

/// The process that started the event's process, when the event names it.
pub fn parent(event: &StoredEvent) -> Option<EntityRef> {
    let pid = number(event, fields::PARENT_PID)?;
    // PID 0 is the idle process, which starts nothing: Windows uses it for "no parent".
    let pid = u32::try_from(pid).ok().filter(|pid| *pid != 0)?;
    let key = ProcessKey {
        pid,
        created_filetime: number(event, fields::PARENT_FILETIME),
    };
    Some(instance(
        event,
        key,
        text(event, fields::PARENT_NAME)
            .or_else(|| text(event, fields::PARENT_PATH).and_then(file_name)),
    ))
}

fn instance(event: &StoredEvent, key: ProcessKey, name: Option<&str>) -> EntityRef {
    let label = name.map_or_else(|| format!("PID {}", key.pid), str::to_owned);
    let mut entity = EntityRef::process(key, &label);
    if key.created_filetime.is_none() {
        entity.id = format!("{}@{}", entity.id, event.id);
    }
    entity
}

pub(crate) fn file(event: &StoredEvent, field: &str) -> Option<EntityRef> {
    text(event, field).map(file_at)
}

pub(crate) fn file_at(path: &str) -> EntityRef {
    let path = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix(r"\??\"))
        .unwrap_or(path);
    EntityRef::named(EntityKind::File, path)
}

pub(crate) fn named(event: &StoredEvent, field: &str, kind: EntityKind) -> Option<EntityRef> {
    text(event, field).map(|name| EntityRef::named(kind, name))
}

pub(crate) fn user(event: &StoredEvent, field: &str) -> Option<EntityRef> {
    // Security log records write a dash where they have no user.
    text(event, field)
        .filter(|name| *name != "-")
        .map(|name| EntityRef::named(EntityKind::User, name))
}

pub(crate) fn remote_address(event: &StoredEvent) -> Option<EntityRef> {
    text(event, fields::REMOTE_ADDRESS).and_then(address)
}

pub(crate) fn domain(event: &StoredEvent) -> Option<EntityRef> {
    text(event, fields::DNS_NAME)
        .map(|name| name.trim_end_matches('.'))
        .filter(|name| !name.is_empty())
        .map(|name| EntityRef::named(EntityKind::Domain, name))
}

pub(crate) fn resolved_addresses(event: &StoredEvent) -> Vec<EntityRef> {
    text(event, fields::DNS_ADDRESSES)
        .into_iter()
        .flat_map(|list| list.split(','))
        .filter_map(address)
        .collect()
}

/// The same address can be written in several ways, so its parsed form is the identity.
fn address(text: &str) -> Option<EntityRef> {
    let without_zone = text.trim().split('%').next()?;
    let address = without_zone.parse::<IpAddr>().ok()?.to_canonical();
    (!address.is_unspecified()).then(|| EntityRef::named(EntityKind::Address, &address.to_string()))
}

pub(crate) fn text<'a>(event: &'a StoredEvent, field: &str) -> Option<&'a str> {
    event
        .normalized
        .get(field)?
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn number(event: &StoredEvent, field: &str) -> Option<u64> {
    match event.normalized.get(field)? {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
}

fn file_name(path: &str) -> Option<&str> {
    path.rsplit('\\').next().filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use rustraven_core::EventKind;
    use serde_json::json;

    use super::*;
    use crate::testing::event;

    #[test]
    fn a_pid_without_creation_time_is_its_own_process_in_every_event() {
        let first = event(1, EventKind::LogRecord, Some((40, None)), json!({}));
        let second = event(2, EventKind::LogRecord, Some((40, None)), json!({}));
        assert_eq!(process(&first).unwrap().id, "40:unknown@1");
        assert_ne!(process(&first).unwrap().id, process(&second).unwrap().id);
        assert_eq!(process(&first).unwrap().label, "PID 40");
    }

    #[test]
    fn different_spellings_are_one_entity() {
        assert_eq!(
            address("::ffff:192.0.2.7").unwrap().id,
            address("192.0.2.7").unwrap().id
        );
        assert_eq!(address("fe80::1%12").unwrap().id, "fe80::1");
        assert!(address("0.0.0.0").is_none() && address("not an address").is_none());
        assert_eq!(file_at(r"\\?\C:\A.exe").id, file_at(r"c:\a.EXE").id);
    }

    #[test]
    fn everything_named_is_listed_once() {
        let event = event(
            1,
            EventKind::ProcessCreated,
            Some((40, Some(9))),
            json!({
                "process.name": "a.exe", "process.path": r"C:\a.exe", "file.path": r"C:\A.exe",
                "process.parent_pid": 7, "process.parent_filetime": "5",
                "process.user": r"PC\me", "user.name": "-",
                "dns.name": "Example.com.", "dns.addresses": "192.0.2.1, 192.0.2.2",
            }),
        );
        let ids: Vec<_> = entities(&event).into_iter().map(|e| e.id).collect();
        assert_eq!(
            ids,
            [
                "40:9",
                "7:5",
                r"c:\a.exe",
                "example.com",
                "192.0.2.1",
                "192.0.2.2",
                r"pc\me"
            ]
        );
    }
}
