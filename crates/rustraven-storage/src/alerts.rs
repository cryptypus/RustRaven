use rustraven_core::{EntityRef, Severity, Timestamp};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, QueryBuilder, Sqlite};
use ts_rs::TS;

use crate::{Database, EntityFilter, StorageError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AlertStatus {
    New,
    Investigating,
    FalsePositive,
    Closed,
}

impl AlertStatus {
    const ALL: [Self; 4] = [
        Self::New,
        Self::Investigating,
        Self::FalsePositive,
        Self::Closed,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Investigating => "investigating",
            Self::FalsePositive => "false_positive",
            Self::Closed => "closed",
        }
    }
}

/// What the detection engine found, ready to be stored.
#[derive(Debug, Clone, PartialEq)]
pub struct NewAlert {
    pub rule_id: String,
    pub rule_name: String,
    pub severity: Severity,
    pub confidence: u8,
    pub summary: String,
    pub occurred_at: Timestamp,
    pub event_ids: Vec<i64>,
    pub entities: Vec<EntityRef>,
    /// The complete explanation.
    pub finding: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Alert {
    #[ts(type = "number")]
    pub id: i64,
    pub rule_id: String,
    pub rule_name: String,
    pub severity: Severity,
    /// From 0 to 100.
    pub confidence: u8,
    pub status: AlertStatus,
    pub summary: String,
    pub occurred_at: Timestamp,
    pub created_at: Timestamp,
    #[ts(type = "unknown")]
    pub finding: serde_json::Value,
}

/// All conditions must hold. An empty filter matches every alert.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, deny_unknown_fields)]
#[ts(export)]
pub struct AlertFilter {
    /// Matches any of these; empty matches all.
    pub statuses: Vec<AlertStatus>,
    pub min_severity: Option<Severity>,
    pub rule_id: Option<String>,
    pub entity: Option<EntityFilter>,
}

#[derive(FromRow)]
struct Row {
    id: i64,
    rule_id: String,
    rule_name: String,
    severity: i64,
    confidence: u8,
    status: String,
    summary: String,
    occurred_at: i64,
    created_at: i64,
    finding: String,
}

impl TryFrom<Row> for Alert {
    type Error = StorageError;

    fn try_from(row: Row) -> Result<Self, Self::Error> {
        let damaged = |what: &str| StorageError::Refused(format!("alert {}: {what}", row.id));
        Ok(Self {
            id: row.id,
            severity: Severity::from_rank(row.severity)
                .ok_or_else(|| damaged("severity is out of range"))?,
            status: AlertStatus::ALL
                .into_iter()
                .find(|s| s.as_str() == row.status)
                .ok_or_else(|| damaged("status is not known"))?,
            finding: serde_json::from_str(&row.finding).map_err(|e| damaged(&e.to_string()))?,
            rule_id: row.rule_id,
            rule_name: row.rule_name,
            confidence: row.confidence,
            summary: row.summary,
            occurred_at: Timestamp::from_micros(row.occurred_at),
            created_at: Timestamp::from_micros(row.created_at),
        })
    }
}

const SELECT: &str = "SELECT id, rule_id, rule_name, severity, confidence, status, summary, \
                      occurred_at, created_at, finding FROM alerts";

impl Database {
    /// Stores an alert. Returns `None` if the same rule already raised it for the same
    /// events, for example when a history is evaluated again.
    pub async fn add_alert(&self, alert: &NewAlert) -> Result<Option<Alert>, StorageError> {
        let mut events = alert.event_ids.clone();
        events.sort_unstable();
        events.dedup();
        let identity = format!("{}:{events:?}", alert.rule_id);
        let created_at = Timestamp::now();
        let mut transaction = self.begin_write().await?;
        let id: Option<i64> = sqlx::query_scalar(
            "INSERT INTO alerts (rule_id, rule_name, severity, confidence, status, summary, \
             occurred_at, created_at, finding, identity) \
             VALUES (?, ?, ?, ?, 'new', ?, ?, ?, ?, ?) ON CONFLICT (identity) DO NOTHING \
             RETURNING id",
        )
        .bind(&alert.rule_id)
        .bind(&alert.rule_name)
        .bind(i64::from(alert.severity.rank()))
        .bind(alert.confidence)
        .bind(&alert.summary)
        .bind(alert.occurred_at.as_micros())
        .bind(created_at.as_micros())
        .bind(alert.finding.to_string())
        .bind(identity)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(id) = id else {
            return Ok(None);
        };
        for event in events {
            sqlx::query("INSERT INTO alert_events (alert_id, event_id) VALUES (?, ?)")
                .bind(id)
                .bind(event)
                .execute(&mut *transaction)
                .await?;
        }
        for entity in &alert.entities {
            sqlx::query(
                "INSERT INTO alert_entities (kind, entity, alert_id) VALUES (?, ?, ?) \
                 ON CONFLICT DO NOTHING",
            )
            .bind(entity.kind.as_str())
            .bind(&entity.id)
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(Some(Alert {
            id,
            rule_id: alert.rule_id.clone(),
            rule_name: alert.rule_name.clone(),
            severity: alert.severity,
            confidence: alert.confidence,
            status: AlertStatus::New,
            summary: alert.summary.clone(),
            occurred_at: alert.occurred_at,
            created_at,
            finding: alert.finding.clone(),
        }))
    }

    /// Latest first.
    pub async fn alerts(
        &self,
        filter: &AlertFilter,
        limit: u32,
    ) -> Result<Vec<Alert>, StorageError> {
        let mut query: QueryBuilder<Sqlite> = QueryBuilder::new(SELECT);
        query.push(" WHERE TRUE");
        if !filter.statuses.is_empty() {
            query.push(" AND status IN (");
            let mut list = query.separated(", ");
            for status in &filter.statuses {
                list.push_bind(status.as_str());
            }
            query.push(")");
        }
        if let Some(severity) = filter.min_severity {
            query
                .push(" AND severity >= ")
                .push_bind(i64::from(severity.rank()));
        }
        if let Some(rule) = &filter.rule_id {
            query.push(" AND rule_id = ").push_bind(rule.clone());
        }
        if let Some(entity) = &filter.entity {
            query
                .push(" AND id IN (SELECT alert_id FROM alert_entities WHERE kind = ")
                .push_bind(entity.kind.as_str())
                .push(" AND entity = ")
                .push_bind(entity.id.clone())
                .push(")");
        }
        query
            .push(" ORDER BY occurred_at DESC, id DESC LIMIT ")
            .push_bind(limit);
        let rows: Vec<Row> = query.build_query_as().fetch_all(&self.reader).await?;
        rows.into_iter().map(Alert::try_from).collect()
    }

    pub async fn alert(&self, id: i64) -> Result<Alert, StorageError> {
        let mut query: QueryBuilder<Sqlite> = QueryBuilder::new(SELECT);
        query.push(" WHERE id = ").push_bind(id);
        let row: Option<Row> = query.build_query_as().fetch_optional(&self.reader).await?;
        row.ok_or(StorageError::Missing("the alert"))?.try_into()
    }

    pub async fn set_alert_status(&self, id: i64, status: AlertStatus) -> Result<(), StorageError> {
        let changed = sqlx::query("UPDATE alerts SET status = ? WHERE id = ?")
            .bind(status.as_str())
            .bind(id)
            .execute(&self.writer)
            .await?
            .rows_affected();
        match changed {
            0 => Err(StorageError::Missing("the alert")),
            _ => Ok(()),
        }
    }

    /// How many alerts nobody has looked at.
    pub async fn new_alert_count(&self) -> Result<i64, StorageError> {
        Ok(
            sqlx::query_scalar("SELECT COUNT(*) FROM alerts WHERE status = 'new'")
                .fetch_one(&self.reader)
                .await?,
        )
    }
}
