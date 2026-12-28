use rustraven_core::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::FromRow;
use ts_rs::TS;

use crate::{Database, StorageError, maintenance::Micros};

const MAX_NAME: usize = 200;
const MAX_TEXT: usize = 100_000;
const MAX_EVIDENCE: usize = 1_048_576;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum InvestigationStatus {
    Open,
    Closed,
}

impl InvestigationStatus {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }
}

impl From<String> for InvestigationStatus {
    /// The table only accepts the two known values.
    fn from(value: String) -> Self {
        if value == "closed" {
            Self::Closed
        } else {
            Self::Open
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, FromRow)]
#[ts(export)]
pub struct InvestigationSummary {
    #[ts(type = "number")]
    pub id: i64,
    pub name: String,
    pub description: String,
    #[sqlx(try_from = "String")]
    pub status: InvestigationStatus,
    #[sqlx(try_from = "Micros")]
    pub created_at: Timestamp,
    #[sqlx(try_from = "Micros")]
    pub updated_at: Timestamp,
    #[ts(type = "number")]
    pub evidence: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Investigation {
    pub summary: InvestigationSummary,
    /// By the time it is about, or else the time it was collected.
    pub evidence: Vec<Evidence>,
    pub notes: Vec<Note>,
    pub exports: Vec<Export>,
}

/// A copy of something that was collected. It cannot be changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Evidence {
    #[ts(type = "number")]
    pub id: i64,
    /// `event`, `alert`, `process`, `file` or `connection`.
    pub kind: String,
    pub title: String,
    /// Where the content came from.
    pub source: String,
    pub occurred_at: Option<Timestamp>,
    pub collected_at: Timestamp,
    #[ts(type = "unknown")]
    pub content: serde_json::Value,
    pub sha256: String,
    /// `false` when the content no longer matches its hash.
    pub intact: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct NewEvidence {
    pub kind: String,
    pub title: String,
    pub source: String,
    pub occurred_at: Option<Timestamp>,
    #[ts(type = "unknown")]
    pub content: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, FromRow)]
#[ts(export)]
pub struct Note {
    #[ts(type = "number")]
    pub id: i64,
    pub text: String,
    #[sqlx(try_from = "Micros")]
    pub created_at: Timestamp,
    #[sqlx(try_from = "Micros")]
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, FromRow)]
#[ts(export)]
pub struct Export {
    pub folder: String,
    pub manifest_sha256: String,
    #[sqlx(try_from = "Micros")]
    pub exported_at: Timestamp,
}

#[derive(FromRow)]
struct EvidenceRow {
    id: i64,
    kind: String,
    title: String,
    source: String,
    occurred_at: Option<i64>,
    collected_at: i64,
    content: String,
    sha256: String,
}

impl TryFrom<EvidenceRow> for Evidence {
    type Error = StorageError;

    fn try_from(row: EvidenceRow) -> Result<Self, Self::Error> {
        Ok(Self {
            intact: hash(&row.content) == row.sha256,
            content: serde_json::from_str(&row.content)
                .map_err(|e| StorageError::Refused(format!("evidence {}: {e}", row.id)))?,
            id: row.id,
            kind: row.kind,
            title: row.title,
            source: row.source,
            occurred_at: row.occurred_at.map(Timestamp::from_micros),
            collected_at: Timestamp::from_micros(row.collected_at),
            sha256: row.sha256,
        })
    }
}

fn hash(content: &str) -> String {
    Sha256::digest(content.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn checked_name(name: &str) -> Result<&str, StorageError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        let message = format!("a name must have 1 to {MAX_NAME} characters");
        return Err(StorageError::Refused(message));
    }
    Ok(name)
}

fn checked_text(text: &str) -> Result<&str, StorageError> {
    if text.len() > MAX_TEXT {
        return Err(StorageError::Refused("the text is too long".to_owned()));
    }
    Ok(text)
}

const SUMMARY: &str = "SELECT id, name, description, status, created_at, updated_at, \
                       (SELECT COUNT(*) FROM evidence WHERE investigation_id = i.id) AS evidence \
                       FROM investigations i";

impl Database {
    /// Open ones first, then by the latest change.
    pub async fn investigations(&self) -> Result<Vec<InvestigationSummary>, StorageError> {
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(SUMMARY);
        query.push(" ORDER BY status = 'closed', updated_at DESC, id DESC");
        Ok(query.build_query_as().fetch_all(&self.reader).await?)
    }

    pub async fn investigation(&self, id: i64) -> Result<Investigation, StorageError> {
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(SUMMARY);
        query.push(" WHERE id = ").push_bind(id);
        let summary = query
            .build_query_as()
            .fetch_optional(&self.reader)
            .await?
            .ok_or(StorageError::Missing("the investigation"))?;
        let evidence: Vec<EvidenceRow> = sqlx::query_as(
            "SELECT id, kind, title, source, occurred_at, collected_at, content, sha256 \
             FROM evidence WHERE investigation_id = ? \
             ORDER BY COALESCE(occurred_at, collected_at), id",
        )
        .bind(id)
        .fetch_all(&self.reader)
        .await?;
        let notes = sqlx::query_as(
            "SELECT id, text, created_at, updated_at FROM investigation_notes \
             WHERE investigation_id = ? ORDER BY id",
        )
        .bind(id)
        .fetch_all(&self.reader)
        .await?;
        let exports = sqlx::query_as(
            "SELECT folder, manifest_sha256, exported_at FROM investigation_exports \
             WHERE investigation_id = ? ORDER BY id DESC",
        )
        .bind(id)
        .fetch_all(&self.reader)
        .await?;
        Ok(Investigation {
            summary,
            evidence: evidence
                .into_iter()
                .map(Evidence::try_from)
                .collect::<Result<_, _>>()?,
            notes,
            exports,
        })
    }

    pub async fn create_investigation(
        &self,
        name: &str,
        description: &str,
    ) -> Result<i64, StorageError> {
        let now = Timestamp::now().as_micros();
        Ok(sqlx::query(
            "INSERT INTO investigations (name, description, created_at, updated_at) \
             VALUES (?, ?, ?, ?)",
        )
        .bind(checked_name(name)?)
        .bind(checked_text(description)?)
        .bind(now)
        .bind(now)
        .execute(&self.writer)
        .await?
        .last_insert_rowid())
    }

    pub async fn update_investigation(
        &self,
        id: i64,
        name: &str,
        description: &str,
        status: InvestigationStatus,
    ) -> Result<(), StorageError> {
        let changed = sqlx::query(
            "UPDATE investigations SET name = ?, description = ?, status = ?, updated_at = ? \
             WHERE id = ?",
        )
        .bind(checked_name(name)?)
        .bind(checked_text(description)?)
        .bind(status.as_str())
        .bind(Timestamp::now().as_micros())
        .bind(id)
        .execute(&self.writer)
        .await?
        .rows_affected();
        found(changed, "the investigation")
    }

    pub async fn delete_investigation(&self, id: i64) -> Result<(), StorageError> {
        let changed = sqlx::query("DELETE FROM investigations WHERE id = ?")
            .bind(id)
            .execute(&self.writer)
            .await?
            .rows_affected();
        found(changed, "the investigation")
    }

    /// Adds a copy of `evidence`. Adding the same content again is refused.
    pub async fn add_evidence(
        &self,
        investigation: i64,
        evidence: &NewEvidence,
    ) -> Result<i64, StorageError> {
        let content = evidence.content.to_string();
        if content.len() > MAX_EVIDENCE {
            return Err(StorageError::Refused(
                "the evidence is too large".to_owned(),
            ));
        }
        let mut transaction = self.begin_write().await?;
        touch(&mut transaction, investigation).await?;
        let result = sqlx::query(
            "INSERT INTO evidence (investigation_id, kind, title, source, occurred_at, \
             collected_at, content, sha256) VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT (investigation_id, sha256) DO NOTHING",
        )
        .bind(investigation)
        .bind(&evidence.kind)
        .bind(checked_text(&evidence.title)?)
        .bind(&evidence.source)
        .bind(evidence.occurred_at.map(Timestamp::as_micros))
        .bind(Timestamp::now().as_micros())
        .bind(&content)
        .bind(hash(&content))
        .execute(&mut *transaction)
        .await?;
        if result.rows_affected() == 0 {
            return Err(StorageError::Exists("this evidence"));
        }
        transaction.commit().await?;
        Ok(result.last_insert_rowid())
    }

    pub async fn remove_evidence(&self, id: i64) -> Result<(), StorageError> {
        let changed = sqlx::query("DELETE FROM evidence WHERE id = ?")
            .bind(id)
            .execute(&self.writer)
            .await?
            .rows_affected();
        found(changed, "the evidence")
    }

    /// Adds a note, or changes one when `note` is given.
    pub async fn save_note(
        &self,
        investigation: i64,
        note: Option<i64>,
        text: &str,
    ) -> Result<(), StorageError> {
        let text = checked_text(text)?;
        let now = Timestamp::now().as_micros();
        let mut transaction = self.begin_write().await?;
        touch(&mut transaction, investigation).await?;
        let changed = match note {
            Some(id) => {
                sqlx::query(
                    "UPDATE investigation_notes SET text = ?, updated_at = ? \
                     WHERE id = ? AND investigation_id = ?",
                )
                .bind(text)
                .bind(now)
                .bind(id)
                .bind(investigation)
                .execute(&mut *transaction)
                .await?
            }
            None => {
                sqlx::query(
                    "INSERT INTO investigation_notes (investigation_id, text, created_at, \
                     updated_at) VALUES (?, ?, ?, ?)",
                )
                .bind(investigation)
                .bind(text)
                .bind(now)
                .bind(now)
                .execute(&mut *transaction)
                .await?
            }
        };
        found(changed.rows_affected(), "the note")?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn delete_note(&self, id: i64) -> Result<(), StorageError> {
        let changed = sqlx::query("DELETE FROM investigation_notes WHERE id = ?")
            .bind(id)
            .execute(&self.writer)
            .await?
            .rows_affected();
        found(changed, "the note")
    }

    pub async fn record_export(
        &self,
        investigation: i64,
        folder: &str,
        manifest_sha256: &str,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO investigation_exports (investigation_id, folder, manifest_sha256, \
             exported_at) VALUES (?, ?, ?, ?)",
        )
        .bind(investigation)
        .bind(folder)
        .bind(manifest_sha256)
        .bind(Timestamp::now().as_micros())
        .execute(&self.writer)
        .await?;
        Ok(())
    }
}

/// Marks an investigation as changed, which also checks that it exists.
async fn touch(
    transaction: &mut sqlx::Transaction<'static, sqlx::Sqlite>,
    investigation: i64,
) -> Result<(), StorageError> {
    let changed = sqlx::query("UPDATE investigations SET updated_at = ? WHERE id = ?")
        .bind(Timestamp::now().as_micros())
        .bind(investigation)
        .execute(&mut **transaction)
        .await?
        .rows_affected();
    found(changed, "the investigation")
}

fn found(rows: u64, what: &'static str) -> Result<(), StorageError> {
    match rows {
        0 => Err(StorageError::Missing(what)),
        _ => Ok(()),
    }
}
