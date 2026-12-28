//! Rules, saved searches, indicator lists and extension approvals: what the user adds to
//! RustRaven, stored as they entered it.

use rustraven_core::Timestamp;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use ts_rs::TS;

use crate::{Database, StorageError, maintenance::Micros};

const KEPT_VERSIONS: i64 = 50;

/// A rule written or changed by the user.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct UserRule {
    pub rule_id: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, FromRow)]
#[ts(export)]
pub struct RuleVersion {
    #[ts(type = "number")]
    pub id: i64,
    pub source: String,
    #[sqlx(try_from = "Micros")]
    pub saved_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, FromRow)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct SavedSearch {
    pub name: String,
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct IndicatorList {
    pub name: String,
    /// `None` for a file the user imported.
    pub address: Option<String>,
    pub content: String,
    #[sqlx(try_from = "Micros")]
    pub received_at: Timestamp,
}

impl Database {
    pub async fn user_rules(&self) -> Result<Vec<UserRule>, StorageError> {
        Ok(
            sqlx::query_as("SELECT rule_id, source FROM rules ORDER BY rule_id")
                .fetch_all(&self.reader)
                .await?,
        )
    }

    /// Saves a rule and keeps the text as a new version, unless it is unchanged.
    pub async fn save_rule(&self, rule_id: &str, source: &str) -> Result<(), StorageError> {
        let now = Timestamp::now().as_micros();
        let mut transaction = self.begin_write().await?;
        sqlx::query(
            "INSERT INTO rules (rule_id, source, saved_at) VALUES (?, ?, ?) \
             ON CONFLICT (rule_id) DO UPDATE SET source = excluded.source, \
             saved_at = excluded.saved_at",
        )
        .bind(rule_id)
        .bind(source)
        .bind(now)
        .execute(&mut *transaction)
        .await?;
        sqlx::query(
            "INSERT INTO rule_versions (rule_id, source, saved_at) SELECT ?1, ?2, ?3 \
             WHERE ?2 IS NOT (SELECT source FROM rule_versions WHERE rule_id = ?1 \
             ORDER BY id DESC LIMIT 1)",
        )
        .bind(rule_id)
        .bind(source)
        .bind(now)
        .execute(&mut *transaction)
        .await?;
        sqlx::query(
            "DELETE FROM rule_versions WHERE rule_id = ?1 AND id NOT IN \
             (SELECT id FROM rule_versions WHERE rule_id = ?1 ORDER BY id DESC LIMIT ?2)",
        )
        .bind(rule_id)
        .bind(KEPT_VERSIONS)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Removes a user's rule, which brings back a built-in rule with the same id. Its
    /// versions are kept.
    pub async fn delete_rule(&self, rule_id: &str) -> Result<(), StorageError> {
        let changed = sqlx::query("DELETE FROM rules WHERE rule_id = ?")
            .bind(rule_id)
            .execute(&self.writer)
            .await?
            .rows_affected();
        match changed {
            0 => Err(StorageError::Missing("the rule")),
            _ => Ok(()),
        }
    }

    /// Latest first.
    pub async fn rule_versions(&self, rule_id: &str) -> Result<Vec<RuleVersion>, StorageError> {
        Ok(sqlx::query_as(
            "SELECT id, source, saved_at FROM rule_versions WHERE rule_id = ? ORDER BY id DESC",
        )
        .bind(rule_id)
        .fetch_all(&self.reader)
        .await?)
    }

    pub async fn rule_switches(&self) -> Result<Vec<(String, bool)>, StorageError> {
        Ok(sqlx::query_as("SELECT rule_id, enabled FROM rule_switches")
            .fetch_all(&self.reader)
            .await?)
    }

    pub async fn switch_rule(&self, rule_id: &str, enabled: bool) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO rule_switches (rule_id, enabled) VALUES (?, ?) \
             ON CONFLICT (rule_id) DO UPDATE SET enabled = excluded.enabled",
        )
        .bind(rule_id)
        .bind(enabled)
        .execute(&self.writer)
        .await?;
        Ok(())
    }

    pub async fn saved_searches(&self) -> Result<Vec<SavedSearch>, StorageError> {
        Ok(
            sqlx::query_as("SELECT name, query FROM saved_searches ORDER BY name")
                .fetch_all(&self.reader)
                .await?,
        )
    }

    pub async fn save_search(&self, search: &SavedSearch) -> Result<(), StorageError> {
        let name = search.name.trim();
        if name.is_empty() || name.len() > 100 || search.query.len() > 1_000 {
            let message = "a search needs a name of up to 100 characters".to_owned();
            return Err(StorageError::Refused(message));
        }
        sqlx::query(
            "INSERT INTO saved_searches (name, query) VALUES (?, ?) \
             ON CONFLICT (name) DO UPDATE SET query = excluded.query",
        )
        .bind(name)
        .bind(&search.query)
        .execute(&self.writer)
        .await?;
        Ok(())
    }

    pub async fn delete_search(&self, name: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM saved_searches WHERE name = ?")
            .bind(name)
            .execute(&self.writer)
            .await?;
        Ok(())
    }

    pub async fn indicator_lists(&self) -> Result<Vec<IndicatorList>, StorageError> {
        Ok(sqlx::query_as(
            "SELECT name, address, content, received_at FROM indicator_lists ORDER BY name",
        )
        .fetch_all(&self.reader)
        .await?)
    }

    pub async fn save_indicator_list(&self, list: &IndicatorList) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO indicator_lists (name, address, content, received_at) \
             VALUES (?, ?, ?, ?) ON CONFLICT (name) DO UPDATE SET \
             address = excluded.address, content = excluded.content, \
             received_at = excluded.received_at",
        )
        .bind(&list.name)
        .bind(&list.address)
        .bind(&list.content)
        .bind(list.received_at.as_micros())
        .execute(&self.writer)
        .await?;
        Ok(())
    }

    pub async fn delete_indicator_list(&self, name: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM indicator_lists WHERE name = ?")
            .bind(name)
            .execute(&self.writer)
            .await?;
        Ok(())
    }

    /// The hash of the content that was approved, by extension.
    pub async fn extension_approvals(&self) -> Result<Vec<(String, String)>, StorageError> {
        Ok(
            sqlx::query_as("SELECT extension_id, sha256 FROM extension_approvals")
                .fetch_all(&self.reader)
                .await?,
        )
    }

    /// Approves exactly this content. `None` withdraws the approval.
    pub async fn approve_extension(
        &self,
        extension_id: &str,
        sha256: Option<&str>,
    ) -> Result<(), StorageError> {
        match sha256 {
            Some(sha256) => {
                sqlx::query(
                    "INSERT INTO extension_approvals (extension_id, sha256, approved_at) \
                     VALUES (?, ?, ?) ON CONFLICT (extension_id) DO UPDATE SET \
                     sha256 = excluded.sha256, approved_at = excluded.approved_at",
                )
                .bind(extension_id)
                .bind(sha256)
                .bind(Timestamp::now().as_micros())
                .execute(&self.writer)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM extension_approvals WHERE extension_id = ?")
                    .bind(extension_id)
                    .execute(&self.writer)
                    .await?;
            }
        }
        Ok(())
    }
}
