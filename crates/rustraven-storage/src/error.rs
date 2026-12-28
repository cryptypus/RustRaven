use std::{io, path::PathBuf};

use rustraven_core::UnknownVariant;
use sqlx::migrate::MigrateError;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("could not create the data folder {path}: {source}")]
    CreateFolder { path: PathBuf, source: io::Error },
    #[error("could not open the database {path}: {source}")]
    Open { path: PathBuf, source: sqlx::Error },
    #[error("{path} was created by a newer version of RustRaven")]
    NewerSchema { path: PathBuf },
    #[error("could not update the database {path}: {source}")]
    Migrate { path: PathBuf, source: MigrateError },
    #[error(
        "the database was not updated, because it could not be copied to {path} first: {reason}"
    )]
    Backup { path: PathBuf, reason: String },
    #[error("database error: {0}")]
    Query(#[from] sqlx::Error),
    #[error("event {id} is damaged: {reason}")]
    DamagedEvent { id: i64, reason: String },
    #[error("a workspace named {0:?} already exists")]
    WorkspaceExists(String),
    #[error("there is no workspace named {0:?}")]
    WorkspaceMissing(String),
    #[error("a workspace name must be 1 to {max} characters", max = crate::workspaces::MAX_NAME)]
    WorkspaceName,
    #[error("{0} no longer exists")]
    Missing(&'static str),
    #[error("{0} already exists")]
    Exists(&'static str),
    #[error("{0}")]
    Refused(String),
    #[error("the last workspace cannot be deleted")]
    LastWorkspace,
    #[error("the layout is larger than {max} bytes", max = crate::workspaces::MAX_LAYOUT)]
    LayoutTooLarge,
    #[error("{lost} queued events could not be written before shutdown: {reason}")]
    UnwrittenEvents { lost: usize, reason: String },
}

impl StorageError {
    pub(crate) fn damaged(id: i64, reason: impl Into<String>) -> Self {
        Self::DamagedEvent {
            id,
            reason: reason.into(),
        }
    }

    pub(crate) fn unknown_variant(id: i64) -> impl Fn(UnknownVariant) -> Self {
        move |error| Self::damaged(id, error.to_string())
    }
}
