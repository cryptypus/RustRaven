use rustraven_core::Timestamp;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{Database, StorageError};

pub(crate) const MAX_NAME: usize = 60;
pub(crate) const MAX_LAYOUT: usize = 1_048_576;
const FIRST_NAME: &str = "Default";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WorkspaceSummary {
    pub name: String,
    pub last_used_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Workspace {
    pub name: String,
    /// `None` when no layout was saved yet.
    #[ts(type = "unknown")]
    pub layout: Option<serde_json::Value>,
}

impl Database {
    /// Ordered by name.
    pub async fn workspaces(&self) -> Result<Vec<WorkspaceSummary>, StorageError> {
        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT name, last_used_at FROM workspaces ORDER BY name")
                .fetch_all(&self.reader)
                .await?;
        Ok(rows
            .into_iter()
            .map(|(name, used)| WorkspaceSummary {
                name,
                last_used_at: Timestamp::from_micros(used),
            })
            .collect())
    }

    /// Opens a workspace, or the most recently used one when `name` is `None`. The
    /// first workspace is created on demand.
    pub async fn open_workspace(&self, name: Option<&str>) -> Result<Workspace, StorageError> {
        let mut transaction = self.begin_write().await?;
        let now = Timestamp::now().as_micros();
        if name.is_none() {
            sqlx::query(
                "INSERT INTO workspaces (name, last_used_at) \
                 SELECT ?, ? WHERE NOT EXISTS (SELECT 1 FROM workspaces)",
            )
            .bind(FIRST_NAME)
            .bind(now)
            .execute(&mut *transaction)
            .await?;
        }
        let row: Option<(i64, String, Option<String>)> = sqlx::query_as(
            "SELECT id, name, layout FROM workspaces WHERE ?1 IS NULL OR name = ?1 \
             ORDER BY last_used_at DESC, id DESC LIMIT 1",
        )
        .bind(name)
        .fetch_optional(&mut *transaction)
        .await?;
        let (id, name, layout) =
            row.ok_or_else(|| StorageError::WorkspaceMissing(name.unwrap_or_default().to_owned()))?;
        sqlx::query("UPDATE workspaces SET last_used_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        // The column only accepts valid JSON, so text that does not parse means damage
        // that the integrity check would report. The default layout still works.
        let layout = layout.and_then(|text| serde_json::from_str(&text).ok());
        Ok(Workspace { name, layout })
    }

    pub async fn create_workspace(
        &self,
        name: &str,
        layout: Option<&serde_json::Value>,
    ) -> Result<(), StorageError> {
        let name = checked_name(name)?;
        let result = sqlx::query(
            "INSERT INTO workspaces (name, layout, last_used_at) VALUES (?, ?, ?) \
             ON CONFLICT DO NOTHING",
        )
        .bind(name)
        .bind(layout.map(checked_layout).transpose()?)
        .bind(Timestamp::now().as_micros())
        .execute(&self.writer)
        .await?;
        match result.rows_affected() {
            0 => Err(StorageError::WorkspaceExists(name.to_owned())),
            _ => Ok(()),
        }
    }

    pub async fn save_workspace(
        &self,
        name: &str,
        layout: &serde_json::Value,
    ) -> Result<(), StorageError> {
        let result = sqlx::query("UPDATE workspaces SET layout = ? WHERE name = ?")
            .bind(checked_layout(layout)?)
            .bind(name)
            .execute(&self.writer)
            .await?;
        found(result.rows_affected(), name)
    }

    pub async fn rename_workspace(&self, from: &str, to: &str) -> Result<(), StorageError> {
        let to = checked_name(to)?;
        let result = sqlx::query("UPDATE workspaces SET name = ? WHERE name = ?")
            .bind(to)
            .bind(from)
            .execute(&self.writer)
            .await
            .map_err(|error| match &error {
                sqlx::Error::Database(e) if e.is_unique_violation() => {
                    StorageError::WorkspaceExists(to.to_owned())
                }
                _ => error.into(),
            })?;
        found(result.rows_affected(), from)
    }

    pub async fn delete_workspace(&self, name: &str) -> Result<(), StorageError> {
        let mut transaction = self.begin_write().await?;
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM workspaces")
            .fetch_one(&mut *transaction)
            .await?;
        let result = sqlx::query("DELETE FROM workspaces WHERE name = ?")
            .bind(name)
            .execute(&mut *transaction)
            .await?;
        found(result.rows_affected(), name)?;
        if count <= 1 {
            // Dropping the transaction undoes the deletion.
            return Err(StorageError::LastWorkspace);
        }
        transaction.commit().await?;
        Ok(())
    }
}

fn found(rows: u64, name: &str) -> Result<(), StorageError> {
    match rows {
        0 => Err(StorageError::WorkspaceMissing(name.to_owned())),
        _ => Ok(()),
    }
}

fn checked_name(name: &str) -> Result<&str, StorageError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(StorageError::WorkspaceName);
    }
    Ok(name)
}

fn checked_layout(layout: &serde_json::Value) -> Result<String, StorageError> {
    let text = layout.to_string();
    if text.len() > MAX_LAYOUT {
        return Err(StorageError::LayoutTooLarge);
    }
    Ok(text)
}
