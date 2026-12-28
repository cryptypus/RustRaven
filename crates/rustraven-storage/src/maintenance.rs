use std::{fs, path::Path, time::Instant};

use rustraven_core::Timestamp;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use ts_rs::TS;

use crate::{Database, StorageError};

/// Small enough that collection never waits long for the write connection.
const DELETE_BATCH: i64 = 2_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DatabaseStats {
    pub path: String,
    #[ts(type = "number")]
    pub schema_version: i64,
    /// Database file plus its write-ahead log.
    #[ts(type = "number")]
    pub size_bytes: u64,
    #[ts(type = "number")]
    pub events: i64,
    pub oldest_event: Option<Timestamp>,
    /// Events observed but never stored, over the life of this database.
    #[ts(type = "number")]
    pub lost_events: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IntegrityReport {
    pub checked_at: Timestamp,
    pub duration_ms: u32,
    /// Empty when SQLite found no damage.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct CollectionGap {
    pub collector: String,
    #[sqlx(try_from = "Micros")]
    pub started_at: Timestamp,
    #[sqlx(try_from = "Micros")]
    pub ended_at: Timestamp,
    pub lost_events: i64,
}

/// Lets SQLx read a [`Timestamp`] without the core crate depending on SQLx.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(transparent)]
pub struct Micros(i64);

impl From<Micros> for Timestamp {
    fn from(value: Micros) -> Self {
        Self::from_micros(value.0)
    }
}

impl Database {
    pub async fn stats(&self) -> Result<DatabaseStats, StorageError> {
        let (schema_version, events, oldest, lost_events): (i64, i64, Option<i64>, i64) =
            sqlx::query_as(
                "SELECT (SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations), \
                 (SELECT COUNT(*) FROM events), \
                 (SELECT MIN(occurred_at) FROM events), \
                 (SELECT COALESCE(SUM(lost_events), 0) FROM collection_gaps)",
            )
            .fetch_one(&self.reader)
            .await?;
        let wal = {
            let mut name = self.path().as_os_str().to_owned();
            name.push("-wal");
            name
        };
        Ok(DatabaseStats {
            path: self.path().display().to_string(),
            schema_version,
            size_bytes: file_size(self.path()) + file_size(Path::new(&wal)),
            events,
            oldest_event: oldest.map(Timestamp::from_micros),
            lost_events,
        })
    }

    pub async fn check_integrity(&self) -> Result<IntegrityReport, StorageError> {
        let started = Instant::now();
        let mut problems: Vec<String> = sqlx::query_scalar("PRAGMA integrity_check(50)")
            .fetch_all(&self.reader)
            .await?;
        problems.retain(|line| line != "ok");
        Ok(IntegrityReport {
            checked_at: Timestamp::now(),
            duration_ms: u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX),
            problems,
        })
    }

    /// Deletes events that occurred before `cutoff` and records how many. Events that an
    /// alert refers to are kept, as they are what explains it.
    pub async fn delete_events_before(&self, cutoff: Timestamp) -> Result<u64, StorageError> {
        let mut run: Option<i64> = None;
        let mut total = 0;
        loop {
            let mut transaction = self.begin_write().await?;
            let deleted = sqlx::query(
                "DELETE FROM events WHERE id IN \
                 (SELECT id FROM events WHERE occurred_at < ? \
                 AND id NOT IN (SELECT event_id FROM alert_events) \
                 ORDER BY occurred_at LIMIT ?)",
            )
            .bind(cutoff.as_micros())
            .bind(DELETE_BATCH)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
            if deleted == 0 {
                return Ok(total);
            }
            total += deleted;
            // Recorded with each batch, so an interrupted run is still accounted for.
            let count = deleted.cast_signed();
            run = Some(match run {
                None => sqlx::query(
                    "INSERT INTO retention_runs (ran_at, cutoff, deleted_events) VALUES (?, ?, ?)",
                )
                .bind(Timestamp::now().as_micros())
                .bind(cutoff.as_micros())
                .bind(count)
                .execute(&mut *transaction)
                .await?
                .last_insert_rowid(),
                Some(id) => {
                    sqlx::query(
                        "UPDATE retention_runs SET deleted_events = deleted_events + ? WHERE id = ?",
                    )
                    .bind(count)
                    .bind(id)
                    .execute(&mut *transaction)
                    .await?;
                    id
                }
            });
            transaction.commit().await?;
        }
    }

    /// How far a collector had read. See `EventSink::bookmark_blocking`.
    pub async fn bookmark(&self, key: &str) -> Result<Option<String>, StorageError> {
        Ok(
            sqlx::query_scalar("SELECT value FROM bookmarks WHERE key = ?")
                .bind(key)
                .fetch_optional(&self.reader)
                .await?,
        )
    }

    /// Remembers a position of RustRaven itself. Collectors use the writer's queue.
    pub async fn set_bookmark(&self, key: &str, value: &str) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO bookmarks (key, value) VALUES (?, ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&self.writer)
        .await?;
        Ok(())
    }

    pub async fn collection_gaps(&self) -> Result<Vec<CollectionGap>, StorageError> {
        Ok(sqlx::query_as(
            "SELECT collector, started_at, ended_at, lost_events FROM collection_gaps ORDER BY id",
        )
        .fetch_all(&self.reader)
        .await?)
    }
}

/// The write-ahead log is absent after a clean close, which counts as zero bytes.
fn file_size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| m.len())
}
