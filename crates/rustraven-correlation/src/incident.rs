use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use rustraven_core::{EntityKind, EntityRef, Severity, Timestamp};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::EntityGraph;

/// How far up the process tree a common origin is looked for.
const MAX_ANCESTORS: usize = 6;

/// Programs that start most of what runs on a computer. Sharing one of them as an
/// ancestor says nothing.
const COMMON_ANCESTORS: &[&str] = &[
    "csrss.exe",
    "explorer.exe",
    "runtimebroker.exe",
    "services.exe",
    "sihost.exe",
    "smss.exe",
    "svchost.exe",
    "system",
    "taskeng.exe",
    "taskhostw.exe",
    "userinit.exe",
    "wininit.exe",
    "winlogon.exe",
];

/// Files that unrelated activity shares all the time.
const COMMON_FOLDERS: &[&str] = &[r"c:\windows\", r"c:\program files"];

/// An alert or finding, reduced to what grouping needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub id: i64,
    pub at: Timestamp,
    pub severity: Severity,
    pub title: String,
    pub entities: Vec<EntityRef>,
}

/// A suggestion that some alerts belong together. A person decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IncidentProposal {
    /// Alerts in order of time.
    #[ts(type = "number[]")]
    pub signals: Vec<i64>,
    pub first_at: Timestamp,
    pub last_at: Timestamp,
    /// The highest among the alerts.
    pub severity: Severity,
    /// What connects them.
    pub links: Vec<Link>,
}

/// Why two or more alerts were put together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Link {
    pub entity: EntityRef,
    #[ts(type = "number[]")]
    pub signals: Vec<i64>,
    pub reason: String,
}

/// Proposes incidents: alerts that share an entity or a common process ancestor, each no
/// more than `window` after the previous one that does.
///
/// Users, files in Windows and program folders, and system processes such as Explorer do
/// not connect alerts, because nearly everything shares them.
pub fn group(signals: &[Signal], graph: &EntityGraph, window: Duration) -> Vec<IncidentProposal> {
    let window = i64::try_from(window.as_micros()).unwrap_or(i64::MAX);
    let mut ordered: Vec<&Signal> = signals.iter().collect();
    ordered.sort_by_key(|s| (s.at, s.id));

    // What each entity touches, as positions in `ordered`, which are therefore in order
    // of time. `true` marks an alert that names the entity itself.
    let mut shared: BTreeMap<(EntityKind, String), Shared> = BTreeMap::new();
    for (position, signal) in ordered.iter().enumerate() {
        for (entity, named) in connecting(signal, graph) {
            shared
                .entry((entity.kind, entity.id.clone()))
                .or_insert_with(|| Shared {
                    entity,
                    members: Vec::new(),
                })
                .members
                .push((position, named));
        }
    }

    let mut groups = Groups::new(ordered.len());
    let mut links: Vec<(usize, Link)> = Vec::new();
    for item in shared.into_values() {
        for run in item.members.chunk_by(|(a, _), (b, _)| {
            ordered[*b]
                .at
                .as_micros()
                .saturating_sub(ordered[*a].at.as_micros())
                <= window
        }) {
            let [(first, _), rest @ ..] = run else {
                continue;
            };
            if rest.is_empty() {
                continue;
            }
            for (other, _) in rest {
                groups.join(*first, *other);
            }
            links.push((*first, link(&item.entity, run, &ordered)));
        }
    }

    let mut proposals: BTreeMap<usize, IncidentProposal> = BTreeMap::new();
    for (position, signal) in ordered.iter().enumerate() {
        let proposal = proposals
            .entry(groups.root(position))
            .or_insert_with(|| IncidentProposal {
                signals: Vec::new(),
                first_at: signal.at,
                last_at: signal.at,
                severity: signal.severity,
                links: Vec::new(),
            });
        proposal.signals.push(signal.id);
        proposal.last_at = signal.at;
        proposal.severity = proposal.severity.max(signal.severity);
    }
    for (position, link) in links {
        if let Some(proposal) = proposals.get_mut(&groups.root(position)) {
            proposal.links.push(link);
        }
    }
    let mut proposals: Vec<_> = proposals
        .into_values()
        .filter(|p| p.signals.len() > 1)
        .collect();
    proposals.sort_by(|a, b| (a.first_at, &a.signals).cmp(&(b.first_at, &b.signals)));
    proposals
}

struct Shared {
    entity: EntityRef,
    members: Vec<(usize, bool)>,
}

fn link(entity: &EntityRef, run: &[(usize, bool)], ordered: &[&Signal]) -> Link {
    let what = match entity.kind {
        EntityKind::Process => "process",
        EntityKind::File => "file",
        EntityKind::Service => "service",
        EntityKind::Address => "address",
        EntityKind::Domain => "domain",
        EntityKind::RegistryKey => "registry key",
        EntityKind::User => "user",
        EntityKind::Event => "event",
        EntityKind::Alert => "alert",
    };
    let reason = if run.iter().all(|(_, named)| *named) {
        format!("All involve the {what} {}.", entity.label)
    } else {
        format!(
            "All involve {} or processes that descend from it.",
            entity.label
        )
    };
    Link {
        entity: entity.clone(),
        signals: run
            .iter()
            .map(|(position, _)| ordered[*position].id)
            .collect(),
        reason,
    }
}

/// Entities through which an alert can be connected to others, and whether the alert
/// names the entity itself.
fn connecting(signal: &Signal, graph: &EntityGraph) -> Vec<(EntityRef, bool)> {
    let mut found: Vec<(EntityRef, bool)> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |entity: &EntityRef, named: bool| {
        if says_something(entity) && seen.insert((entity.kind, entity.id.clone())) {
            found.push((entity.clone(), named));
        }
    };
    for entity in &signal.entities {
        add(entity, true);
    }
    for entity in &signal.entities {
        if entity.kind == EntityKind::Process {
            for ancestor in graph.ancestors(entity, MAX_ANCESTORS) {
                add(&ancestor, false);
            }
        }
    }
    found
}

fn says_something(entity: &EntityRef) -> bool {
    match entity.kind {
        EntityKind::Process => {
            let name = entity.label.to_lowercase();
            // Without a creation time, equal text does not mean the same process.
            !entity.id.ends_with(":unknown") && !COMMON_ANCESTORS.contains(&name.as_str())
        }
        EntityKind::File => !COMMON_FOLDERS.iter().any(|f| entity.id.starts_with(f)),
        EntityKind::Address => entity
            .id
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| !address.is_loopback()),
        EntityKind::User | EntityKind::Alert => false,
        EntityKind::Service | EntityKind::Domain | EntityKind::RegistryKey | EntityKind::Event => {
            true
        }
    }
}

/// Disjoint sets, named by their earliest member.
struct Groups(Vec<usize>);

impl Groups {
    fn new(len: usize) -> Self {
        Self((0..len).collect())
    }

    fn root(&mut self, mut item: usize) -> usize {
        while self.0[item] != item {
            self.0[item] = self.0[self.0[item]];
            item = self.0[item];
        }
        item
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}

#[cfg(test)]
mod tests {
    use rustraven_core::{ProcessKey, Provenance, Relation, RelationKind};

    use super::*;

    fn process(pid: u32, name: &str) -> EntityRef {
        let key = ProcessKey {
            pid,
            created_filetime: Some(1),
        };
        EntityRef::process(key, name)
    }

    fn started(parent: &EntityRef, child: &EntityRef) -> Relation {
        Relation {
            from: parent.clone(),
            to: child.clone(),
            kind: RelationKind::Started,
            provenance: Provenance::Observed { event_id: 1 },
            at: Timestamp::from_micros(0),
        }
    }

    fn signal(id: i64, seconds: i64, entities: &[&EntityRef]) -> Signal {
        Signal {
            id,
            at: Timestamp::from_micros(seconds * 1_000_000),
            severity: if id == 2 {
                Severity::High
            } else {
                Severity::Low
            },
            title: format!("alert {id}"),
            entities: entities.iter().map(|e| (*e).clone()).collect(),
        }
    }

    const WINDOW: Duration = Duration::from_secs(60);

    #[test]
    fn a_common_ancestor_connects_alerts_and_is_named() {
        let (word, one, two) = (
            process(1, "winword.exe"),
            process(2, "cmd.exe"),
            process(3, "powershell.exe"),
        );
        let graph = EntityGraph::new([started(&word, &one), started(&word, &two)]);
        let found = group(
            &[signal(2, 20, &[&two]), signal(1, 0, &[&one])],
            &graph,
            WINDOW,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].signals, [1, 2]);
        assert_eq!(found[0].severity, Severity::High);
        assert_eq!(found[0].links.len(), 1);
        assert_eq!(
            found[0].links[0].reason,
            "All involve winword.exe or processes that descend from it."
        );
    }

    #[test]
    fn explorer_and_users_do_not_connect_alerts() {
        let (explorer, one, two) = (
            process(1, "explorer.exe"),
            process(2, "a.exe"),
            process(3, "b.exe"),
        );
        let user = EntityRef::named(EntityKind::User, r"PC\me");
        let shell = EntityRef::named(EntityKind::File, r"C:\Windows\System32\cmd.exe");
        let graph = EntityGraph::new([started(&explorer, &one), started(&explorer, &two)]);
        let signals = [
            signal(1, 0, &[&one, &user, &shell]),
            signal(2, 1, &[&two, &user, &shell]),
        ];
        assert!(group(&signals, &graph, WINDOW).is_empty());
    }

    #[test]
    fn time_separates_groups_and_connects_chains() {
        let domain = EntityRef::named(EntityKind::Domain, "example.com");
        let signals: Vec<_> = [(1, 0), (2, 50), (3, 100), (4, 300), (5, 310)]
            .map(|(id, at)| signal(id, at, &[&domain]))
            .into();
        let found = group(&signals, &EntityGraph::default(), WINDOW);
        let ids: Vec<_> = found.iter().map(|p| p.signals.clone()).collect();
        assert_eq!(ids, [vec![1, 2, 3], vec![4, 5]]);
        assert_eq!(
            found[0].links[0].reason,
            "All involve the domain example.com."
        );
    }

    #[test]
    fn different_entities_join_one_incident_through_a_shared_alert() {
        let domain = EntityRef::named(EntityKind::Domain, "example.com");
        let file = EntityRef::named(EntityKind::File, r"C:\Users\me\a.exe");
        let signals = [
            signal(1, 0, &[&domain]),
            signal(2, 1, &[&domain, &file]),
            signal(3, 2, &[&file]),
        ];
        let found = group(&signals, &EntityGraph::default(), WINDOW);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].signals.len(), found[0].links.len()), (3, 2));
        let mut reversed = signals.to_vec();
        reversed.reverse();
        assert_eq!(group(&reversed, &EntityGraph::default(), WINDOW), found);
    }
}
