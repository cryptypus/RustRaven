//! Relationships between entities.
//!
//! [`relations`] turns one event into statements such as "this process connected to this
//! address", each saying whether Windows reported it or RustRaven concluded it.
//! [`EntityGraph`] merges them, and [`group`] proposes which alerts belong together.
//!
//! A process is identified by its PID and creation time. When an event has only the PID,
//! the process gets an identity of its own that contains the event's number, so that it is
//! never confused with another process that had the same PID.

mod entities;
mod graph;
mod incident;
mod relations;

pub use entities::{entities, parent, process};
pub use graph::{EntityGraph, GraphEdge, GraphNode, Subgraph};
pub use incident::{IncidentProposal, Link, Signal, group};
pub use relations::relations;

#[cfg(test)]
mod testing;
