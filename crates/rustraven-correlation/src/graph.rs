use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use rustraven_core::{EntityKind, EntityRef, Provenance, Relation, RelationKind, Timestamp};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

type NodeKey = (EntityKind, String);

/// Entities and how they relate. Adding the same relations in the same order always gives
/// the same graph and the same answers.
#[derive(Debug, Clone, Default)]
pub struct EntityGraph {
    nodes: BTreeMap<NodeKey, Node>,
    edges: Vec<GraphEdge>,
    known: HashMap<(NodeKey, NodeKey, RelationKind), usize>,
    unidentified: u64,
}

#[derive(Debug, Clone)]
struct Node {
    entity: EntityRef,
    edges: Vec<usize>,
}

/// One kind of relation between two entities, however many times it was seen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GraphEdge {
    pub from: EntityRef,
    pub to: EntityRef,
    pub kind: RelationKind,
    /// The earliest observation if there is one, otherwise the earliest conclusion.
    pub provenance: Provenance,
    pub first_at: Timestamp,
    pub last_at: Timestamp,
    #[ts(type = "number")]
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GraphNode {
    pub entity: EntityRef,
    /// Number of relations between this entity and the one that was asked about.
    pub distance: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Subgraph {
    /// Nearest first.
    pub nodes: Vec<GraphNode>,
    /// Every relation between two of the nodes.
    pub edges: Vec<GraphEdge>,
    /// `true` when the limit left out entities that are within the depth.
    pub truncated: bool,
}

impl EntityGraph {
    pub fn new(relations: impl IntoIterator<Item = Relation>) -> Self {
        let mut graph = Self::default();
        for relation in relations {
            graph.add(relation);
        }
        graph
    }

    pub fn add(&mut self, mut relation: Relation) {
        self.separate(&mut relation.from);
        self.separate(&mut relation.to);
        let from = self.node(&relation.from);
        let to = self.node(&relation.to);
        let next = self.edges.len();
        let index = *self
            .known
            .entry((from.clone(), to.clone(), relation.kind))
            .or_insert(next);
        if let Some(edge) = self.edges.get_mut(index) {
            edge.include(relation);
            return;
        }
        self.edges.push(GraphEdge {
            from: relation.from,
            to: relation.to,
            kind: relation.kind,
            provenance: relation.provenance,
            first_at: relation.at,
            last_at: relation.at,
            count: 1,
        });
        for key in HashSet::from([from, to]) {
            if let Some(node) = self.nodes.get_mut(&key) {
                node.edges.push(index);
            }
        }
    }

    /// A process whose creation time is not known cannot be shown to be the same as any
    /// other. [`relations`](crate::relations) already gives it an identity per event;
    /// relations from elsewhere get one here.
    fn separate(&mut self, entity: &mut EntityRef) {
        if entity.kind == EntityKind::Process && entity.id.ends_with(":unknown") {
            self.unidentified += 1;
            entity.id = format!("{}#{}", entity.id, self.unidentified);
        }
    }

    fn node(&mut self, entity: &EntityRef) -> NodeKey {
        let key = key(entity);
        let node = self.nodes.entry(key.clone()).or_insert_with(|| Node {
            entity: entity.clone(),
            edges: Vec::new(),
        });
        // An event may know only the PID while a later one also knows the name.
        if node.entity.label.starts_with("PID ") && !entity.label.starts_with("PID ") {
            node.entity.label.clone_from(&entity.label);
        }
        key
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn contains(&self, entity: &EntityRef) -> bool {
        self.nodes.contains_key(&key(entity))
    }

    /// Relations to and from the entity, earliest first.
    pub fn neighbours(&self, entity: &EntityRef) -> Vec<GraphEdge> {
        self.sorted_edges(&key(entity))
            .into_iter()
            .map(|edge| self.labelled(edge))
            .collect()
    }

    /// Entities within `depth` relations, at most `limit` including the entity itself.
    /// Nearer entities come first, then those related earliest. Empty if the entity is
    /// not in the graph.
    pub fn around(&self, entity: &EntityRef, depth: u32, limit: usize) -> Subgraph {
        let start = key(entity);
        if limit == 0 || !self.nodes.contains_key(&start) {
            return Subgraph::default();
        }
        let mut seen = HashSet::from([start.clone()]);
        let mut order = vec![(start.clone(), 0)];
        let mut queue = VecDeque::from([(start, 0)]);
        let mut truncated = false;
        while let Some((current, distance)) = queue.pop_front() {
            if distance == depth {
                continue;
            }
            for edge in self.sorted_edges(&current) {
                let from = key(&edge.from);
                let other = if from == current { key(&edge.to) } else { from };
                if seen.contains(&other) {
                    continue;
                }
                if order.len() == limit {
                    truncated = true;
                    break;
                }
                seen.insert(other.clone());
                order.push((other.clone(), distance + 1));
                queue.push_back((other, distance + 1));
            }
            if truncated {
                break;
            }
        }
        let nodes = order
            .iter()
            .filter_map(|(key, distance)| {
                Some(GraphNode {
                    entity: self.nodes.get(key)?.entity.clone(),
                    distance: *distance,
                })
            })
            .collect();
        let mut indexes: Vec<usize> = order
            .iter()
            .filter_map(|(key, _)| self.nodes.get(key))
            .flat_map(|node| node.edges.iter().copied())
            .collect();
        indexes.sort_unstable();
        indexes.dedup();
        let mut edges: Vec<&GraphEdge> = indexes
            .into_iter()
            .filter_map(|index| self.edges.get(index))
            .filter(|edge| seen.contains(&key(&edge.from)) && seen.contains(&key(&edge.to)))
            .collect();
        edges.sort_by(|a, b| a.order().cmp(&b.order()));
        Subgraph {
            nodes,
            edges: edges.into_iter().map(|e| self.labelled(e)).collect(),
            truncated,
        }
    }

    /// The processes that led to this one, nearest first, at most `limit`.
    pub fn ancestors(&self, process: &EntityRef, limit: usize) -> Vec<EntityRef> {
        let mut found: Vec<EntityRef> = Vec::new();
        let mut current = key(process);
        while found.len() < limit {
            let Some(parent) = self
                .sorted_edges(&current)
                .into_iter()
                .find(|edge| edge.kind == RelationKind::Started && key(&edge.to) == current)
                .map(|edge| key(&edge.from))
            else {
                break;
            };
            // Damaged input could contain a circle.
            if parent == key(process) || found.iter().any(|e| key(e) == parent) {
                break;
            }
            if let Some(node) = self.nodes.get(&parent) {
                found.push(node.entity.clone());
            }
            current = parent;
        }
        found
    }

    fn sorted_edges(&self, key: &NodeKey) -> Vec<&GraphEdge> {
        let mut edges: Vec<&GraphEdge> = self
            .nodes
            .get(key)
            .into_iter()
            .flat_map(|node| &node.edges)
            .filter_map(|index| self.edges.get(*index))
            .collect();
        edges.sort_by(|a, b| a.order().cmp(&b.order()));
        edges
    }

    /// The edge with the best label known for each entity.
    fn labelled(&self, edge: &GraphEdge) -> GraphEdge {
        let current = |entity: &EntityRef| {
            self.nodes
                .get(&key(entity))
                .map_or_else(|| entity.clone(), |node| node.entity.clone())
        };
        GraphEdge {
            from: current(&edge.from),
            to: current(&edge.to),
            ..edge.clone()
        }
    }
}

impl GraphEdge {
    fn include(&mut self, relation: Relation) {
        self.count += 1;
        let observed = |basis: &Provenance| matches!(basis, Provenance::Observed { .. });
        let better = match (observed(&self.provenance), observed(&relation.provenance)) {
            (false, true) => true,
            (true, false) => false,
            _ => relation.at < self.first_at,
        };
        if better {
            self.provenance = relation.provenance;
        }
        self.first_at = self.first_at.min(relation.at);
        self.last_at = self.last_at.max(relation.at);
    }

    fn order(&self) -> impl Ord + '_ {
        (
            self.first_at,
            (self.from.kind, &self.from.id),
            (self.to.kind, &self.to.id),
            self.kind as u8,
        )
    }
}

fn key(entity: &EntityRef) -> NodeKey {
    (entity.kind, entity.id.clone())
}

#[cfg(test)]
mod tests {
    use rustraven_core::{EventKind, ProcessKey, StoredEvent};
    use serde_json::json;

    use super::*;
    use crate::{relations, testing::event};

    fn process(pid: u32, created: Option<u64>) -> EntityRef {
        let key = ProcessKey {
            pid,
            created_filetime: created,
        };
        EntityRef::process(key, &format!("{pid}.exe"))
    }

    fn start(id: i64, pid: u32, parent: u32) -> StoredEvent {
        event(
            id,
            EventKind::ProcessCreated,
            Some((pid, Some(1))),
            json!({
                "process.name": format!("{pid}.exe"), "process.path": r"C:\a.exe",
                "process.parent_pid": parent, "process.parent_filetime": "1",
            }),
        )
    }

    fn graph(events: &[StoredEvent]) -> EntityGraph {
        EntityGraph::new(events.iter().flat_map(relations))
    }

    #[test]
    fn repeated_relations_are_one_edge() {
        let mut second = start(2, 20, 10);
        second.id = 9;
        let graph = graph(&[start(1, 20, 10), second]);
        let edges = graph.neighbours(&process(10, Some(1)));
        assert_eq!(edges.len(), 1);
        assert_eq!(
            (edges[0].count, edges[0].first_at.as_micros()),
            (2, 1_000_000)
        );
        assert_eq!(edges[0].provenance, Provenance::Observed { event_id: 1 });
        // The parent was known only by PID when it was first mentioned.
        assert_eq!(edges[0].from.label, "PID 10");
    }

    #[test]
    fn a_later_event_supplies_a_missing_name() {
        let graph = graph(&[start(1, 20, 10), start(2, 10, 5)]);
        assert_eq!(
            graph.neighbours(&process(20, Some(1)))[0].from.label,
            "10.exe"
        );
    }

    #[test]
    fn an_observation_replaces_a_conclusion() {
        let connection = event(
            1,
            EventKind::NetworkConnection,
            Some((20, Some(1))),
            json!({"process.path": r"C:\a.exe"}),
        );
        let graph = graph(&[connection, start(2, 20, 10)]);
        let file = &graph.neighbours(&process(20, Some(1)))[0];
        assert_eq!(file.kind, RelationKind::RunsFrom);
        assert_eq!(file.provenance, Provenance::Observed { event_id: 2 });
    }

    #[test]
    fn processes_without_creation_time_are_never_merged() {
        let relation = || Relation {
            from: process(5, None),
            to: process(6, Some(1)),
            kind: RelationKind::Started,
            provenance: Provenance::Observed { event_id: 1 },
            at: Timestamp::from_micros(0),
        };
        let graph = EntityGraph::new([relation(), relation()]);
        assert_eq!(graph.len(), 3);
        assert!(!graph.contains(&process(5, None)));
    }

    #[test]
    fn depth_and_limit_are_respected() {
        let graph = graph(&[start(1, 20, 10), start(2, 30, 20), start(3, 40, 30)]);
        let near = graph.around(&process(20, Some(1)), 1, 100);
        let ids: Vec<_> = near.nodes.iter().map(|n| n.entity.id.as_str()).collect();
        assert_eq!(ids, ["20:1", "10:1", r"c:\a.exe", "30:1"]);
        assert!(!near.truncated);
        assert_eq!(near.edges.len(), 4);

        let few = graph.around(&process(20, Some(1)), 5, 2);
        assert_eq!((few.nodes.len(), few.edges.len()), (2, 1));
        assert!(few.truncated);
        assert!(graph.around(&process(99, Some(1)), 3, 10).nodes.is_empty());
    }

    #[test]
    fn ancestors_end_at_a_circle() {
        let line = graph(&[start(1, 20, 10), start(2, 30, 20)]);
        let ids = |graph: &EntityGraph, pid| -> Vec<String> {
            let found = graph.ancestors(&process(pid, Some(1)), 8);
            found.into_iter().map(|e| e.id).collect()
        };
        assert_eq!(ids(&line, 30), ["20:1", "10:1"]);
        let circle = graph(&[start(1, 20, 10), start(2, 10, 20)]);
        assert_eq!(ids(&circle, 20), ["10:1"]);
    }
}
