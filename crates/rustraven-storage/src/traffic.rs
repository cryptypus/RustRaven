//! Sessions of the HTTP proxy, and its rules. The contents are defined by
//! `rustraven-traffic`; this only keeps them.

use rustraven_core::Timestamp;
use sqlx::FromRow;

use crate::{Database, StorageError};

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct HttpSessionRow {
    /// When it started, in microseconds.
    pub id: i64,
    pub ended_at: Option<i64>,
    pub exchanges: i64,
}

impl Database {
    pub async fn start_http_session(&self, id: i64) -> Result<(), StorageError> {
        sqlx::query("INSERT INTO http_sessions (id) VALUES (?)")
            .bind(id)
            .execute(&self.writer)
            .await?;
        Ok(())
    }

    /// An empty session is not worth keeping.
    pub async fn end_http_session(&self, id: i64) -> Result<(), StorageError> {
        sqlx::query("UPDATE http_sessions SET ended_at = ? WHERE id = ?")
            .bind(Timestamp::now().as_micros())
            .bind(id)
            .execute(&self.writer)
            .await?;
        sqlx::query(
            "DELETE FROM http_sessions WHERE id = ?1 \
             AND NOT EXISTS (SELECT 1 FROM http_exchanges WHERE session_id = ?1)",
        )
        .bind(id)
        .execute(&self.writer)
        .await?;
        Ok(())
    }

    /// Latest first.
    pub async fn http_sessions(&self) -> Result<Vec<HttpSessionRow>, StorageError> {
        Ok(sqlx::query_as(
            "SELECT id, ended_at, \
             (SELECT COUNT(*) FROM http_exchanges WHERE session_id = s.id) AS exchanges \
             FROM http_sessions s ORDER BY id DESC",
        )
        .fetch_all(&self.reader)
        .await?)
    }

    pub async fn delete_http_session(&self, id: i64) -> Result<(), StorageError> {
        let done = sqlx::query("DELETE FROM http_sessions WHERE id = ?")
            .bind(id)
            .execute(&self.writer)
            .await?;
        match done.rows_affected() {
            0 => Err(StorageError::Missing("the session")),
            _ => Ok(()),
        }
    }

    pub async fn delete_http_sessions_before(&self, cutoff: Timestamp) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM http_sessions WHERE id < ?")
            .bind(cutoff.as_micros())
            .execute(&self.writer)
            .await?;
        Ok(())
    }

    pub async fn delete_http_exchanges(
        &self,
        session: i64,
        ids: &[u32],
    ) -> Result<(), StorageError> {
        let list = ids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        sqlx::query(
            "DELETE FROM http_exchanges WHERE session_id = ? \
             AND id IN (SELECT value FROM json_each(?))",
        )
        .bind(session)
        .bind(format!("[{list}]"))
        .execute(&self.writer)
        .await?;
        Ok(())
    }

    pub async fn save_http_exchange(
        &self,
        session: i64,
        id: u32,
        details: &str,
        request_body: &[u8],
        response_body: &[u8],
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO http_exchanges (session_id, id, details, request_body, response_body) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(session)
        .bind(id)
        .bind(details)
        .bind(request_body)
        .bind(response_body)
        .execute(&self.writer)
        .await?;
        Ok(())
    }

    /// The details of every exchange, oldest first.
    pub async fn http_exchanges(&self, session: i64) -> Result<Vec<String>, StorageError> {
        Ok(sqlx::query_scalar(
            "SELECT details FROM http_exchanges WHERE session_id = ? ORDER BY id",
        )
        .bind(session)
        .fetch_all(&self.reader)
        .await?)
    }

    /// The bodies of a request and its response.
    pub async fn http_bodies(
        &self,
        session: i64,
        id: u32,
    ) -> Result<(Vec<u8>, Vec<u8>), StorageError> {
        sqlx::query_as(
            "SELECT request_body, response_body FROM http_exchanges \
             WHERE session_id = ? AND id = ?",
        )
        .bind(session)
        .bind(id)
        .fetch_optional(&self.reader)
        .await?
        .ok_or(StorageError::Missing("the request"))
    }

    pub async fn http_rules(&self) -> Result<Vec<String>, StorageError> {
        Ok(
            sqlx::query_scalar("SELECT rule FROM http_rules ORDER BY position")
                .fetch_all(&self.reader)
                .await?,
        )
    }

    /// Replaces all rules.
    pub async fn save_http_rules(&self, rules: &[String]) -> Result<(), StorageError> {
        let mut transaction = self.begin_write().await?;
        sqlx::query("DELETE FROM http_rules")
            .execute(&mut *transaction)
            .await?;
        for rule in rules {
            sqlx::query("INSERT INTO http_rules (rule) VALUES (?)")
                .bind(rule)
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}
