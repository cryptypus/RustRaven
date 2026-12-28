//! Domain types and configuration shared by every RustRaven crate.

mod config;
mod entity;
mod event;
pub mod fields;
mod paths;
mod process;
mod severity;
mod time;

pub use config::{
    AppearanceConfig, CollectionConfig, Config, ConfigError, ConfigStore, LogLevel, LoggingConfig,
    StorageConfig, Theme,
};
pub use entity::{EntityKind, EntityRef, Provenance, Relation, RelationKind, entities_of};
pub use event::{EventKind, EventSource, NewEvent, StoredEvent};
pub use paths::{DataPaths, PathError};
pub use process::ProcessKey;
pub use severity::Severity;
pub use time::Timestamp;

/// Returned when stored or received text does not name a known variant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind}: {value:?}")]
pub struct UnknownVariant {
    pub kind: &'static str,
    pub value: String,
}
