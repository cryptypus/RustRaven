use rustraven_core::{ProcessKey, Timestamp};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use ts_rs::TS;

use crate::{Database, StorageError};

/// A process that is running or has ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProcessRecord {
    /// The creation time is always known here.
    pub key: ProcessKey,
    pub name: String,
    pub path: Option<String>,
    pub command_line: Option<String>,
    pub user: Option<String>,
    /// Without a creation time when the parent could not be verified.
    pub parent: Option<ProcessKey>,
    pub parent_name: Option<String>,
    pub started_at: Timestamp,
    /// `None` while it runs, or when RustRaven was closed when it ended.
    pub ended_at: Option<Timestamp>,
    pub last_seen_at: Timestamp,
}

#[derive(FromRow)]
struct Row {
    pid: u32,
    filetime: i64,
    name: String,
    path: Option<String>,
    command_line: Option<String>,
    user: Option<String>,
    parent_pid: Option<u32>,
    parent_filetime: Option<i64>,
    parent_name: Option<String>,
    started_at: i64,
    ended_at: Option<i64>,
    last_seen_at: i64,
}

impl From<Row> for ProcessRecord {
    fn from(row: Row) -> Self {
        Self {
            key: ProcessKey {
                pid: row.pid,
                created_filetime: Some(row.filetime.cast_unsigned()),
            },
            name: row.name,
            path: row.path,
            command_line: row.command_line,
            user: row.user,
            parent: row.parent_pid.map(|pid| ProcessKey {
                pid,
                created_filetime: row.parent_filetime.map(i64::cast_unsigned),
            }),
            parent_name: row.parent_name,
            started_at: Timestamp::from_micros(row.started_at),
            ended_at: row.ended_at.map(Timestamp::from_micros),
            last_seen_at: Timestamp::from_micros(row.last_seen_at),
        }
    }
}

impl Database {
    /// Adds processes, or completes what is known about them. Details once known are not
    /// replaced by missing ones. Records without a creation time are skipped.
    pub async fn record_processes(&self, records: &[ProcessRecord]) -> Result<(), StorageError> {
        let mut transaction = self.begin_write().await?;
        for record in records {
            let Some(filetime) = record.key.created_filetime else {
                continue;
            };
            sqlx::query(
                "INSERT INTO processes (pid, filetime, name, path, command_line, user, \
                 parent_pid, parent_filetime, parent_name, started_at, ended_at, last_seen_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT (pid, filetime) DO UPDATE SET \
                 path = COALESCE(excluded.path, path), \
                 command_line = COALESCE(excluded.command_line, command_line), \
                 user = COALESCE(excluded.user, user), \
                 parent_pid = COALESCE(excluded.parent_pid, parent_pid), \
                 parent_filetime = COALESCE(excluded.parent_filetime, parent_filetime), \
                 parent_name = COALESCE(excluded.parent_name, parent_name), \
                 ended_at = COALESCE(excluded.ended_at, ended_at), \
                 last_seen_at = MAX(excluded.last_seen_at, last_seen_at)",
            )
            .bind(record.key.pid)
            .bind(filetime.cast_signed())
            .bind(&record.name)
            .bind(&record.path)
            .bind(&record.command_line)
            .bind(&record.user)
            .bind(record.parent.map(|p| p.pid))
            .bind(
                record
                    .parent
                    .and_then(|p| p.created_filetime)
                    .map(u64::cast_signed),
            )
            .bind(&record.parent_name)
            .bind(record.started_at.as_micros())
            .bind(record.ended_at.map(Timestamp::as_micros))
            .bind(record.last_seen_at.as_micros())
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn process(&self, key: ProcessKey) -> Result<Option<ProcessRecord>, StorageError> {
        let row: Option<Row> =
            sqlx::query_as("SELECT * FROM processes WHERE pid = ? AND filetime = ?")
                .bind(key.pid)
                .bind(key.created_filetime.map(u64::cast_signed))
                .fetch_optional(&self.reader)
                .await?;
        Ok(row.map(Into::into))
    }

    /// Processes that have ended, latest first, optionally only those whose name or path
    /// contains `text`. One that was not seen since `seen_before` ended unnoticed, because
    /// RustRaven was closed.
    pub async fn ended_processes(
        &self,
        text: &str,
        seen_before: Timestamp,
        limit: u32,
    ) -> Result<Vec<ProcessRecord>, StorageError> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT * FROM processes WHERE (ended_at IS NOT NULL OR last_seen_at < ?3) \
             AND (instr(lower(name), ?1) OR instr(lower(COALESCE(path, '')), ?1)) \
             ORDER BY started_at DESC LIMIT ?2",
        )
        .bind(text.to_lowercase())
        .bind(limit)
        .bind(seen_before.as_micros())
        .fetch_all(&self.reader)
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    /// Children of a process, including ended ones, oldest first.
    pub async fn recorded_children(
        &self,
        key: ProcessKey,
    ) -> Result<Vec<ProcessRecord>, StorageError> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT * FROM processes WHERE parent_pid = ? AND parent_filetime = ? \
             ORDER BY started_at LIMIT 500",
        )
        .bind(key.pid)
        .bind(key.created_filetime.map(u64::cast_signed))
        .fetch_all(&self.reader)
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    /// Forgets ended processes that were last seen before `cutoff`.
    pub async fn delete_processes_before(&self, cutoff: Timestamp) -> Result<u64, StorageError> {
        Ok(sqlx::query("DELETE FROM processes WHERE last_seen_at < ?")
            .bind(cutoff.as_micros())
            .execute(&self.writer)
            .await?
            .rows_affected())
    }
}
