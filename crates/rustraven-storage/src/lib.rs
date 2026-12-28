//! SQLite persistence: migrations, bounded writes, queries and retention.

mod alerts;
mod database;
mod error;
mod events;
mod investigations;
mod library;
mod maintenance;
mod processes;
mod traffic;
mod workspaces;
mod writer;

pub use alerts::{Alert, AlertFilter, AlertStatus, NewAlert};
pub use database::{Database, backup_path};
pub use error::StorageError;
pub use events::{EntityFilter, EventActivity, EventCursor, EventFilter, EventPage, MAX_PAGE_SIZE};
pub use investigations::{
    Evidence, Export, Investigation, InvestigationStatus, InvestigationSummary, NewEvidence, Note,
};
pub use library::{IndicatorList, RuleVersion, SavedSearch, UserRule};
pub use maintenance::{CollectionGap, DatabaseStats, IntegrityReport};
pub use processes::ProcessRecord;
pub use traffic::HttpSessionRow;
pub use workspaces::{Workspace, WorkspaceSummary};
pub use writer::{Detached, EventSink, EventWriter, SubmitError, WriterConfig, WriterStats};
