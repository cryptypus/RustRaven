//! Relationships around an entity, read from stored events, alerts and process history.

use std::{collections::HashSet, time::Duration};

use rustraven_core::{
    EntityKind, EntityRef, ProcessKey, Provenance, Relation, RelationKind, StoredEvent,
};
use rustraven_correlation::{EntityGraph, IncidentProposal, Signal, Subgraph, group, relations};
use rustraven_ipc::IncidentView;
use rustraven_storage::{
    Alert, AlertFilter, AlertStatus, Database, EntityFilter, EventFilter, ProcessRecord,
    StorageError,
};

const MAX_DEPTH: u32 = 4;
const MAX_NODES: usize = 120;
/// Entities whose events are read. A step further out is only followed from these.
const MAX_LOOKUPS: usize = 60;
const EVENTS_PER_ENTITY: u32 = 200;
const ALERTS_PER_ENTITY: u32 = 20;
const INCIDENT_ALERTS: u32 = 500;
const INCIDENT_WINDOW: Duration = Duration::from_secs(60 * 60);

pub(crate) async fn around(
    database: &Database,
    entity: &EntityRef,
    depth: u32,
) -> Result<Subgraph, StorageError> {
    let depth = depth.clamp(1, MAX_DEPTH);
    let mut graph = EntityGraph::default();
    let mut looked_up = HashSet::new();
    let mut frontier = vec![entity.clone()];
    for _ in 0..depth {
        for entity in std::mem::take(&mut frontier) {
            if looked_up.len() == MAX_LOOKUPS {
                break;
            }
            if looked_up.insert((entity.kind, entity.id.clone())) {
                for relation in relations_of(database, &entity).await? {
                    graph.add(relation);
                }
            }
        }
        // Everything reached so far that has not been read yet.
        let reached = graph.around(entity, depth, MAX_NODES);
        frontier = reached
            .nodes
            .into_iter()
            .map(|node| node.entity)
            .filter(|e| !looked_up.contains(&(e.kind, e.id.clone())))
            .filter(|e| !is_shared_by_everything(e))
            .collect();
    }
    Ok(graph.around(entity, depth, MAX_NODES))
}

/// Following a user account would connect every process with every other.
fn is_shared_by_everything(entity: &EntityRef) -> bool {
    matches!(entity.kind, EntityKind::User | EntityKind::Event)
}

async fn relations_of(
    database: &Database,
    entity: &EntityRef,
) -> Result<Vec<Relation>, StorageError> {
    if entity.kind == EntityKind::Alert {
        let Ok(id) = entity.id.parse() else {
            return Ok(Vec::new());
        };
        return Ok(alert_relations(&database.alert(id).await?));
    }
    let named = EntityFilter {
        kind: entity.kind,
        id: entity.id.clone(),
    };
    let filter = EventFilter {
        entity: Some(named.clone()),
        ..Default::default()
    };
    let page = database.events(&filter, None, EVENTS_PER_ENTITY).await?;
    let mut found: Vec<_> = page.events.iter().flat_map(relations).collect();
    let filter = AlertFilter {
        entity: Some(named),
        ..Default::default()
    };
    for alert in database.alerts(&filter, ALERTS_PER_ENTITY).await? {
        found.extend(alert_relations(&alert));
    }
    if let Some(key) = process_key(entity) {
        if let Some(record) = database.process(key).await? {
            found.extend(parent_relation(&record));
        }
        for child in database.recorded_children(key).await? {
            found.extend(parent_relation(&child));
        }
    }
    Ok(found)
}

fn process_key(entity: &EntityRef) -> Option<ProcessKey> {
    let (pid, filetime) = entity.id.split_once(':')?;
    (entity.kind == EntityKind::Process).then_some(ProcessKey {
        pid: pid.parse().ok()?,
        created_filetime: Some(filetime.parse().ok()?),
    })
}

/// Processes that started before RustRaven have no event about their start.
fn parent_relation(record: &ProcessRecord) -> Option<Relation> {
    let parent = record.parent.filter(|key| key.created_filetime.is_some())?;
    Some(Relation {
        from: EntityRef::process(parent, record.parent_name.as_deref().unwrap_or("process")),
        to: EntityRef::process(record.key, &record.name),
        kind: RelationKind::Started,
        provenance: Provenance::Inferred {
            reason: "Windows lists it as the parent, and it is older".to_owned(),
        },
        at: record.started_at,
    })
}

fn alert_relations(alert: &Alert) -> Vec<Relation> {
    let from = EntityRef {
        kind: EntityKind::Alert,
        id: alert.id.to_string(),
        label: alert.rule_name.clone(),
    };
    entities_of_alert(alert)
        .into_iter()
        .map(|to| Relation {
            from: from.clone(),
            to,
            kind: RelationKind::About,
            provenance: Provenance::Inferred {
                reason: format!("rule {}", alert.rule_id),
            },
            at: alert.occurred_at,
        })
        .collect()
}

fn entities_of_alert(alert: &Alert) -> Vec<EntityRef> {
    let entities = alert.finding.get("entities").cloned().unwrap_or_default();
    serde_json::from_value(entities).unwrap_or_default()
}

/// The relationships within a set of events, such as the evidence of an investigation.
pub(crate) fn among(events: &[StoredEvent], alerts: &[Alert]) -> Subgraph {
    let mut graph = EntityGraph::default();
    let mut nodes = Vec::new();
    let found = events.iter().flat_map(relations);
    for relation in found.chain(alerts.iter().flat_map(alert_relations)) {
        for entity in [&relation.from, &relation.to] {
            if !nodes.contains(entity) {
                nodes.push(entity.clone());
            }
        }
        graph.add(relation);
    }
    let mut all = Subgraph::default();
    // Evidence often falls into parts that are not connected with each other.
    for entity in &nodes {
        if all.nodes.iter().any(|node| node.entity == *entity) {
            continue;
        }
        let room = MAX_NODES.saturating_sub(all.nodes.len());
        if room == 0 {
            all.truncated = true;
            break;
        }
        let part = graph.around(entity, u32::MAX, room);
        all.nodes.extend(part.nodes);
        all.edges.extend(part.edges);
        all.truncated |= part.truncated;
    }
    all
}

/// Groups alerts that nobody has closed.
pub(crate) async fn incidents(database: &Database) -> Result<Vec<IncidentView>, StorageError> {
    let filter = AlertFilter {
        statuses: vec![AlertStatus::New, AlertStatus::Investigating],
        ..Default::default()
    };
    let alerts = database.alerts(&filter, INCIDENT_ALERTS).await?;
    let mut graph = EntityGraph::default();
    let mut signals = Vec::new();
    for alert in &alerts {
        let entities = entities_of_alert(alert);
        for entity in entities.iter().filter(|e| e.kind == EntityKind::Process) {
            let Some(key) = process_key(entity) else {
                continue;
            };
            for ancestor in ancestors(database, key).await? {
                graph.add(ancestor);
            }
        }
        signals.push(Signal {
            id: alert.id,
            at: alert.occurred_at,
            severity: alert.severity,
            title: alert.rule_name.clone(),
            entities,
        });
    }
    Ok(group(&signals, &graph, INCIDENT_WINDOW)
        .into_iter()
        .map(|proposal| view(proposal, &alerts))
        .collect())
}

fn view(proposal: IncidentProposal, alerts: &[Alert]) -> IncidentView {
    let mut reasons: Vec<String> = proposal.links.into_iter().map(|link| link.reason).collect();
    reasons.dedup();
    IncidentView {
        reason: reasons.join(". "),
        alerts: proposal
            .signals
            .iter()
            .filter_map(|id| alerts.iter().find(|alert| alert.id == *id).cloned())
            .collect(),
    }
}

async fn ancestors(
    database: &Database,
    mut key: ProcessKey,
) -> Result<Vec<Relation>, StorageError> {
    const MAX_ANCESTORS: usize = 16;
    let mut found = Vec::new();
    while found.len() < MAX_ANCESTORS {
        let Some(record) = database.process(key).await? else {
            break;
        };
        let Some(relation) = parent_relation(&record) else {
            break;
        };
        found.push(relation);
        match record.parent {
            Some(parent) => key = parent,
            None => break,
        }
    }
    Ok(found)
}
