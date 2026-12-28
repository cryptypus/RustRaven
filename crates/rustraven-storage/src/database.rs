use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use sqlx::{
    Sqlite, SqlitePool, Transaction,
    migrate::{MigrateError, Migrator},
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

use crate::StorageError;

static MIGRATIONS: Migrator = sqlx::migrate!("./migrations");

const READ_CONNECTIONS: u32 = 4;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Where the copy from before the latest update is kept.
pub fn backup_path(database: &Path) -> PathBuf {
    let mut name = database.as_os_str().to_owned();
    name.push(".before-update");
    name.into()
}

/// Copies a database that a new version of RustRaven is about to change. Only the latest
/// copy is kept. Without a copy the update does not start.
async fn back_up_before_update(writer: &SqlitePool, path: &Path) -> Result<(), StorageError> {
    let known: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_schema WHERE type = 'table' AND name = '_sqlx_migrations'",
    )
    .fetch_one(writer)
    .await?;
    if known == 0 {
        return Ok(());
    }
    let applied: Option<i64> = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(writer)
        .await?;
    let latest = MIGRATIONS.iter().map(|migration| migration.version).max();
    if applied.is_none() || applied >= latest {
        return Ok(());
    }

    let backup = backup_path(path);
    let mut partial = backup.as_os_str().to_owned();
    partial.push(".partial");
    let failed = |reason: String| StorageError::Backup {
        path: backup.clone(),
        reason,
    };
    match fs::remove_file(&partial) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(failed(error.to_string()));
        }
        _ => {}
    }
    sqlx::query("VACUUM INTO ?")
        .bind(partial.to_string_lossy().into_owned())
        .execute(writer)
        .await
        .map_err(|error| failed(error.to_string()))?;
    fs::rename(&partial, &backup).map_err(|error| failed(error.to_string()))
}

/// One write connection and a separate read-only pool on the same WAL database.
#[derive(Debug, Clone)]
pub struct Database {
    pub(crate) writer: SqlitePool,
    pub(crate) reader: SqlitePool,
    path: PathBuf,
}

impl Database {
    /// Opens the database, creating and migrating it as needed.
    pub async fn open(path: impl Into<PathBuf>) -> Result<Self, StorageError> {
        let path = path.into();
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|source| StorageError::CreateFolder {
                path: folder.to_owned(),
                source,
            })?;
        }

        let options = SqliteConnectOptions::new()
            .filename(&path)
            .foreign_keys(true)
            .busy_timeout(BUSY_TIMEOUT);
        let open_error = |source| StorageError::Open {
            path: path.clone(),
            source,
        };

        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                options
                    .clone()
                    .create_if_missing(true)
                    .journal_mode(SqliteJournalMode::Wal)
                    // In WAL mode a power cut can lose the latest transactions but
                    // cannot corrupt the file.
                    .synchronous(SqliteSynchronous::Normal),
            )
            .await
            .map_err(open_error)?;

        if let Err(error) = back_up_before_update(&writer, &path).await {
            writer.close().await;
            return Err(error);
        }
        if let Err(error) = MIGRATIONS.run(&writer).await {
            writer.close().await;
            return Err(match error {
                MigrateError::VersionMissing(_) => StorageError::NewerSchema { path },
                source => StorageError::Migrate { path, source },
            });
        }

        let reader = SqlitePoolOptions::new()
            .max_connections(READ_CONNECTIONS)
            .connect_with(options.read_only(true))
            .await
            .map_err(open_error)?;

        Ok(Self {
            writer,
            reader,
            path,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Takes the write lock up front, so a transaction cannot fail halfway because
    /// another process started writing.
    pub(crate) async fn begin_write(&self) -> Result<Transaction<'static, Sqlite>, sqlx::Error> {
        self.writer.begin_with("BEGIN IMMEDIATE").await
    }

    pub async fn close(&self) {
        self.reader.close().await;
        self.writer.close().await;
    }
}
