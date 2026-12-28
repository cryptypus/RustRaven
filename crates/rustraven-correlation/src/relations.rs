use rustraven_core::{
    EntityKind, EntityRef, EventKind, Provenance, Relation, RelationKind, StoredEvent, fields,
};

use crate::entities::{
    domain, file, file_at, named, parent, process, remote_address, resolved_addresses, text, user,
};

/// What one event says about how entities relate.
///
/// A relation is `Observed` only when the event itself states it. When nothing says who
/// acted, the relation is that the event is about the entity.
pub fn relations(event: &StoredEvent) -> Vec<Relation> {
    let mut out = Relations {
        event,
        found: Vec::new(),
    };
    let actor = process(event);
    if let Some(process) = &actor {
        describe_process(&mut out, process);
    }
    match event.kind {
        EventKind::ProcessCreated => {
            if let (Some(parent), Some(process)) = (parent(event), &actor) {
                out.observed(&parent, process, RelationKind::Started);
            }
        }
        EventKind::ProcessTerminated => {}
        EventKind::ImageLoaded => {
            out.by_actor(&actor, file(event, fields::FILE_PATH), RelationKind::Loaded);
        }
        EventKind::FileChanged => {
            for path in [fields::FILE_PATH, fields::FILE_OLD_PATH] {
                out.by_actor(&actor, file(event, path), RelationKind::Changed);
            }
        }
        EventKind::NetworkConnection => {
            out.by_actor(&actor, remote_address(event), RelationKind::ConnectedTo);
        }
        EventKind::DnsQuery => {
            let domain = domain(event);
            if let Some(domain) = &domain {
                for address in resolved_addresses(event) {
                    out.observed(domain, &address, RelationKind::Resolved);
                }
            }
            out.by_actor(&actor, domain, RelationKind::Resolved);
        }
        EventKind::RegistryChanged => {
            let key = named(event, fields::REGISTRY_KEY, EntityKind::RegistryKey);
            out.by_actor(&actor, key, RelationKind::Changed);
        }
        EventKind::ServiceChanged => service(&mut out, actor.as_ref()),
        EventKind::LogRecord => {
            let service = named(event, fields::SERVICE_NAME, EntityKind::Service);
            for entity in [actor, service, user(event, fields::USER_NAME)] {
                out.about(entity);
            }
        }
    }
    out.found
}

fn describe_process(out: &mut Relations, process: &EntityRef) {
    let event = out.event;
    let facts = [
        (
            file(event, fields::PROCESS_PATH),
            RelationKind::RunsFrom,
            "path",
        ),
        (
            user(event, fields::PROCESS_USER),
            RelationKind::RunsAs,
            "user",
        ),
    ];
    for (entity, kind, what) in facts {
        let Some(entity) = entity else { continue };
        if event.kind == EventKind::ProcessCreated {
            out.observed(process, &entity, kind);
        } else {
            let reason = format!(
                "Event {} is not a process start. It carries the {what} that was known for \
                 this process when the event was recorded.",
                event.id
            );
            out.inferred(process, &entity, kind, reason);
        }
    }
}

fn service(out: &mut Relations, actor: Option<&EntityRef>) {
    let event = out.event;
    let Some(service) = named(event, fields::SERVICE_NAME, EntityKind::Service) else {
        return;
    };
    out.about(Some(service.clone()));
    if let Some(actor) = actor {
        let reason = format!(
            "Event {} names this process, but does not say that it made the change.",
            event.id
        );
        out.inferred(actor, &service, RelationKind::Changed, reason);
    }
    match text(event, fields::SERVICE_PATH).and_then(executable) {
        Some((path, true)) => out.observed(&service, &file_at(path), RelationKind::ServiceOf),
        Some((path, false)) => {
            let reason = "The file was separated from the arguments in the service's command line.";
            out.inferred(
                &service,
                &file_at(path),
                RelationKind::ServiceOf,
                reason.to_owned(),
            );
        }
        None => {}
    }
}

/// The program in a service's command line, and whether it is the whole command line.
fn executable(command: &str) -> Option<(&str, bool)> {
    if let Some(rest) = command.strip_prefix('"') {
        let (path, arguments) = rest.split_once('"')?;
        return Some((path, arguments.trim().is_empty())).filter(|(path, _)| !path.is_empty());
    }
    let end = command
        .to_ascii_lowercase()
        .match_indices(".exe")
        .map(|(start, extension)| start + extension.len())
        .find(|end| matches!(command.as_bytes().get(*end), None | Some(b' ' | b'\t')));
    match end {
        Some(end) => Some((&command[..end], end == command.len())),
        // Drivers have no arguments, and their paths end in .sys.
        None if !command.contains(char::is_whitespace) => Some((command, true)),
        None => None,
    }
}

struct Relations<'a> {
    event: &'a StoredEvent,
    found: Vec<Relation>,
}

impl Relations<'_> {
    fn add(&mut self, from: &EntityRef, to: &EntityRef, kind: RelationKind, basis: Provenance) {
        self.found.push(Relation {
            from: from.clone(),
            to: to.clone(),
            kind,
            provenance: basis,
            at: self.event.occurred_at,
        });
    }

    fn observed(&mut self, from: &EntityRef, to: &EntityRef, kind: RelationKind) {
        let event_id = self.event.id;
        self.add(from, to, kind, Provenance::Observed { event_id });
    }

    fn inferred(&mut self, from: &EntityRef, to: &EntityRef, kind: RelationKind, reason: String) {
        self.add(from, to, kind, Provenance::Inferred { reason });
    }

    fn about(&mut self, entity: Option<EntityRef>) {
        if let Some(entity) = entity {
            let event = EntityRef::event(self.event.id, &self.event.summary);
            self.observed(&event, &entity, RelationKind::About);
        }
    }

    fn by_actor(
        &mut self,
        actor: &Option<EntityRef>,
        entity: Option<EntityRef>,
        kind: RelationKind,
    ) {
        match (actor, entity) {
            (Some(actor), Some(entity)) => self.observed(actor, &entity, kind),
            (None, entity) => self.about(entity),
            (Some(_), None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::event;

    fn described(event: &StoredEvent) -> Vec<String> {
        relations(event)
            .into_iter()
            .map(|r| {
                let basis = match r.provenance {
                    Provenance::Observed { event_id } => {
                        assert_eq!(event_id, event.id);
                        "observed"
                    }
                    Provenance::Inferred { reason } => {
                        assert!(!reason.is_empty());
                        "inferred"
                    }
                };
                format!("{} {:?} {} {basis}", r.from.id, r.kind, r.to.id)
            })
            .collect()
    }

    #[test]
    fn a_process_start_states_its_parent_file_and_user() {
        let event = event(
            3,
            EventKind::ProcessCreated,
            Some((40, Some(9))),
            json!({
                "process.path": r"C:\a.exe", "process.user": r"PC\me",
                "process.parent_pid": 7, "process.parent_filetime": "5",
            }),
        );
        assert_eq!(
            described(&event),
            [
                r"40:9 RunsFrom c:\a.exe observed",
                r"40:9 RunsAs pc\me observed",
                "7:5 Started 40:9 observed",
            ]
        );
    }

    #[test]
    fn a_path_in_another_event_is_only_inferred() {
        let event = event(
            3,
            EventKind::NetworkConnection,
            Some((40, Some(9))),
            json!({"process.path": r"C:\a.exe", "network.remote_address": "192.0.2.1"}),
        );
        assert_eq!(
            described(&event),
            [
                r"40:9 RunsFrom c:\a.exe inferred",
                "40:9 ConnectedTo 192.0.2.1 observed",
            ]
        );
    }

    #[test]
    fn an_unknown_actor_is_not_invented() {
        let file = event(
            3,
            EventKind::FileChanged,
            None,
            json!({"file.path": r"C:\new", "file.old_path": r"C:\old"}),
        );
        assert_eq!(
            described(&file),
            [r"3 About c:\new observed", r"3 About c:\old observed"]
        );
        assert!(described(&event(4, EventKind::FileChanged, None, json!({}))).is_empty());
    }

    #[test]
    fn dns_answers_link_the_domain_to_its_addresses() {
        let event = event(
            3,
            EventKind::DnsQuery,
            Some((40, Some(9))),
            json!({"dns.name": "Example.com", "dns.addresses": "192.0.2.1, 2001:db8::1"}),
        );
        assert_eq!(
            described(&event),
            [
                "example.com Resolved 192.0.2.1 observed",
                "example.com Resolved 2001:db8::1 observed",
                "40:9 Resolved example.com observed",
            ]
        );
    }

    #[test]
    fn a_service_process_is_not_blamed_for_the_change() {
        let event = event(
            3,
            EventKind::ServiceChanged,
            Some((40, Some(9))),
            json!({"service.name": "Updater", "service.path": r#""C:\My App\u.exe" -run"#}),
        );
        assert_eq!(
            described(&event),
            [
                "3 About updater observed",
                "40:9 Changed updater inferred",
                r"updater ServiceOf c:\my app\u.exe inferred",
            ]
        );
    }

    #[test]
    fn service_command_lines_are_split_only_where_it_is_clear() {
        assert_eq!(
            executable(r"C:\Windows\svchost.exe -k x"),
            Some((r"C:\Windows\svchost.exe", false))
        );
        assert_eq!(
            executable(r"C:\My App\a.exe"),
            Some((r"C:\My App\a.exe", true))
        );
        assert_eq!(
            executable(r"\SystemRoot\d.sys"),
            Some((r"\SystemRoot\d.sys", true))
        );
        assert_eq!(executable(r#""C:\unterminated"#), None);
        assert_eq!(executable("two words"), None);
        assert_eq!(executable(r"C:\é.exe x"), Some((r"C:\é.exe", false)));
    }
}
