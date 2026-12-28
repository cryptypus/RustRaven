//! Registry snapshots and change collector. Nothing here writes to the registry.

mod collector;
mod diff;
mod location;
mod snapshot;

pub use collector::RegistryCollector;
pub use diff::{Change, ChangeKind, diff};
pub use snapshot::{KeySnapshot, Snapshot, ValueSnapshot, snapshot};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    #[error("{0} does not start with a registry hive such as HKLM\\ or HKCU\\")]
    NotAKey(String),
    #[error("{key}: {source}")]
    Unreadable {
        key: String,
        source: rustraven_platform::RegistryError,
    },
}
