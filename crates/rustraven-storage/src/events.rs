use rustraven_core::{
    EntityKind, EventKind, EventSource, NewEvent, ProcessKey, Severity, StoredEvent, Timestamp,
    entities_of,
};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, QueryBuilder, Sqlite, Transaction};
use ts_rs::TS;

use crate::{Database, StorageError};

pub const MAX_PAGE_SIZE: u32 = 1_000;

/// Events of one kind within 15 minutes, the largest step that fits every time zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, FromRow)]
#[ts(export)]
pub struct EventActivity {
    /// When the 15 minutes begin, in microseconds.
    #[ts(type = "number")]
    pub from: i64,
    pub kind: String,
    #[ts(type = "number")]
    pub events: i64,
}

/// All conditions must hold. An empty filter matches every event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, deny_unknown_fields)]
#[ts(export)]
pub struct EventFilter {
    /// Matches any of these kinds; empty matches all.
    pub kinds: Vec<EventKind>,
    pub min_severity: Option<Severity>,
    pub pid: Option<u32>,
    /// Inclusive.
    pub from: Option<Timestamp>,
    /// Exclusive.
    pub to: Option<Timestamp>,
    pub collector: Option<String>,
    /// The number assigned by the provider.
    pub event_id: Option<u32>,
    /// Words that must all appear. The last letters of a word may be missing.
    pub text: Option<String>,
    /// Only events that name this entity.
    pub entity: Option<EntityFilter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct EntityFilter {
    pub kind: EntityKind,
    pub id: String,
}

/// Position of the last event on a page. Paging by position stays correct while new
/// events arrive, which paging by offset does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct EventCursor {
    pub occurred_at: Timestamp,
    #[ts(type = "number")]
    pub id: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct EventPage {
    /// Newest first.
    pub events: Vec<StoredEvent>,
    /// Pass to the next query. `None` when there are no older events.
    pub next: Option<EventCursor>,
}

#[derive(FromRow)]
struct EventRow {
    id: i64,
    kind: String,
    severity: i64,
    collector: String,
    provider: String,
    event_id: u32,
    occurred_at: i64,
    recorded_at: i64,
    pid: Option<u32>,
    process_filetime: Option<i64>,
    summary: String,
    normalized: String,
    raw: Option<String>,
}

impl TryFrom<EventRow> for StoredEvent {
    type Error = StorageError;

    fn try_from(row: EventRow) -> Result<Self, Self::Error> {
        let id = row.id;
        Ok(Self {
            id,
            kind: row
                .kind
                .parse()
                .map_err(StorageError::unknown_variant(id))?,
            severity: Severity::from_rank(row.severity)
                .ok_or_else(|| StorageError::damaged(id, "severity is out of range"))?,
            source: EventSource {
                collector: row.collector,
                provider: row.provider,
                event_id: row.event_id,
            },
            occurred_at: Timestamp::from_micros(row.occurred_at),
            recorded_at: Timestamp::from_micros(row.recorded_at),
            process: row.pid.map(|pid| ProcessKey {
                pid,
                created_filetime: row.process_filetime.map(i64::cast_unsigned),
            }),
            summary: row.summary,
            normalized: serde_json::from_str(&row.normalized)
                .map_err(|e| StorageError::damaged(id, e.to_string()))?,
            raw: row.raw,
        })
    }
}

impl Database {
    pub async fn event(&self, id: i64) -> Result<Option<StoredEvent>, StorageError> {
        let mut query = QueryBuilder::new(SELECT);
        query.push(" WHERE id = ").push_bind(id);
        let row: Option<EventRow> = query.build_query_as().fetch_optional(&self.reader).await?;
        row.map(StoredEvent::try_from).transpose()
    }

    /// Events in the order they were stored, starting after `id`.
    pub async fn events_after(
        &self,
        id: i64,
        limit: u32,
    ) -> Result<Vec<StoredEvent>, StorageError> {
        let mut query = QueryBuilder::new(SELECT);
        query.push(" WHERE id > ").push_bind(id);
        query.push(" ORDER BY id LIMIT ").push_bind(limit);
        let rows: Vec<EventRow> = query.build_query_as().fetch_all(&self.reader).await?;
        rows.into_iter().map(StoredEvent::try_from).collect()
    }

    /// How many events happened when, since a time. Leaves out times without any.
    pub async fn event_activity(
        &self,
        since: Timestamp,
    ) -> Result<Vec<EventActivity>, StorageError> {
        Ok(sqlx::query_as(
            "SELECT occurred_at / 900000000 * 900000000 AS \"from\", kind, COUNT(*) AS events \
             FROM events WHERE occurred_at >= ? GROUP BY 1, 2 ORDER BY 1, 2",
        )
        .bind(since.as_micros())
        .fetch_all(&self.reader)
        .await?)
    }

    /// The id of the event stored last, or 0.
    pub async fn latest_event(&self) -> Result<i64, StorageError> {
        Ok(
            sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM events")
                .fetch_one(&self.reader)
                .await?,
        )
    }

    /// Looks events up by id, oldest first. Ids that no longer exist are left out.
    pub async fn events_by_id(&self, ids: &[i64]) -> Result<Vec<StoredEvent>, StorageError> {
        let mut query = QueryBuilder::new(SELECT);
        query.push(" WHERE id IN (");
        let mut list = query.separated(", ");
        for id in ids {
            list.push_bind(*id);
        }
        query.push(") ORDER BY occurred_at, id");
        let rows: Vec<EventRow> = query.build_query_as().fetch_all(&self.reader).await?;
        rows.into_iter().map(StoredEvent::try_from).collect()
    }

    /// Returns up to `limit` events, newest first. `limit` is clamped to
    /// `1..=MAX_PAGE_SIZE`.
    pub async fn events(
        &self,
        filter: &EventFilter,
        after: Option<EventCursor>,
        limit: u32,
    ) -> Result<EventPage, StorageError> {
        let limit = limit.clamp(1, MAX_PAGE_SIZE) as usize;
        let mut query = event_query(filter, after);
        // One extra row shows whether another page exists.
        query.push(" ORDER BY occurred_at DESC, id DESC LIMIT ");
        query.push_bind(limit as i64 + 1);

        let mut rows: Vec<EventRow> = query.build_query_as().fetch_all(&self.reader).await?;
        let more = rows.len() > limit;
        rows.truncate(limit);
        let events = rows
            .into_iter()
            .map(StoredEvent::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        let next = events.last().filter(|_| more).map(|e| EventCursor {
            occurred_at: e.occurred_at,
            id: e.id,
        });
        Ok(EventPage { events, next })
    }
}

const SELECT: &str = "SELECT id, kind, severity, collector, provider, event_id, occurred_at, \
                      recorded_at, pid, process_filetime, summary, normalized, raw FROM events";

fn event_query(filter: &EventFilter, after: Option<EventCursor>) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::new(SELECT);
    query.push(" WHERE TRUE");
    if !filter.kinds.is_empty() {
        query.push(" AND kind IN (");
        let mut kinds = query.separated(", ");
        for kind in &filter.kinds {
            kinds.push_bind(kind.as_str());
        }
        query.push(")");
    }
    if let Some(severity) = filter.min_severity {
        // Written out, because SQLite only uses the index for severe events when it can see
        // that the value is in its range.
        query.push(format!(" AND severity >= {}", severity.rank()));
    }
    if let Some(pid) = filter.pid {
        query.push(" AND pid = ").push_bind(pid);
    }
    if let Some(from) = filter.from {
        query
            .push(" AND occurred_at >= ")
            .push_bind(from.as_micros());
    }
    if let Some(to) = filter.to {
        query.push(" AND occurred_at < ").push_bind(to.as_micros());
    }
    if let Some(collector) = &filter.collector {
        query.push(" AND collector = ").push_bind(collector.clone());
    }
    if let Some(event_id) = filter.event_id {
        query.push(" AND event_id = ").push_bind(event_id);
    }
    if let Some(words) = filter.text.as_deref().and_then(match_expression) {
        query
            .push(" AND id IN (SELECT rowid FROM events_text WHERE words MATCH ")
            .push_bind(words)
            .push(")");
    }
    if let Some(entity) = &filter.entity {
        query
            .push(" AND id IN (SELECT event_id FROM event_entities WHERE kind = ")
            .push_bind(entity.kind.as_str())
            .push(" AND entity = ")
            .push_bind(entity.id.clone())
            .push(")");
    }
    if let Some(cursor) = after {
        query.push(" AND (occurred_at, id) < (");
        query.push_bind(cursor.occurred_at.as_micros());
        query.push(", ").push_bind(cursor.id).push(")");
    }
    query
}

/// Quotes every word, so that nothing the user types is read as search syntax.
fn match_expression(text: &str) -> Option<String> {
    let words: Vec<_> = text
        .split_whitespace()
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// The summary and all values, but not the field names, which every event shares.
fn searchable(event: &NewEvent) -> String {
    let mut words = event.summary.clone();
    for value in event
        .normalized
        .as_object()
        .into_iter()
        .flatten()
        .map(|(_, v)| v)
    {
        words.push(' ');
        match value {
            serde_json::Value::String(text) => words.push_str(text),
            other => words.push_str(&other.to_string()),
        }
    }
    words
}

/// Inserts an event and returns its id, or `None` if its dedup key is already known.
pub(crate) async fn insert(
    transaction: &mut Transaction<'static, Sqlite>,
    event: &NewEvent,
    recorded_at: Timestamp,
) -> Result<Option<i64>, sqlx::Error> {
    let filetime = event.process.and_then(|p| p.created_filetime);
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO events (kind, severity, collector, provider, event_id, occurred_at, \
         recorded_at, pid, process_filetime, summary, normalized, raw, dedup_key) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT (dedup_key) WHERE dedup_key IS NOT NULL DO NOTHING \
         RETURNING id",
    )
    .bind(event.kind.as_str())
    .bind(i64::from(event.severity.rank()))
    .bind(&event.source.collector)
    .bind(&event.source.provider)
    .bind(event.source.event_id)
    .bind(event.occurred_at.as_micros())
    .bind(recorded_at.as_micros())
    .bind(event.process.map(|p| p.pid))
    .bind(filetime.map(u64::cast_signed))
    .bind(&event.summary)
    .bind(event.normalized.to_string())
    .bind(&event.raw)
    .bind(&event.dedup_key)
    .fetch_optional(&mut **transaction)
    .await?;
    let Some(id) = id else {
        return Ok(None);
    };
    sqlx::query("INSERT INTO events_text (rowid, words) VALUES (?, ?)")
        .bind(id)
        .bind(searchable(event))
        .execute(&mut **transaction)
        .await?;
    for entity in entities_of(event.process, &event.normalized) {
        sqlx::query("INSERT INTO event_entities (kind, entity, event_id) VALUES (?, ?, ?)")
            .bind(entity.kind.as_str())
            .bind(entity.id)
            .bind(id)
            .execute(&mut **transaction)
            .await?;
    }
    Ok(Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paging must walk an index: sorting would read every matching event per page.
    #[tokio::test]
    async fn pages_are_read_in_index_order() {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::open(folder.path().join("test.db")).await.unwrap();
        let cursor = EventCursor {
            occurred_at: Timestamp::now(),
            id: 1,
        };
        let filters = [
            EventFilter::default(),
            EventFilter {
                pid: Some(4),
                ..Default::default()
            },
            EventFilter {
                kinds: vec![EventKind::DnsQuery],
                ..Default::default()
            },
        ];
        for filter in filters {
            let mut query = QueryBuilder::new("EXPLAIN QUERY PLAN ");
            let sql = event_query(&filter, Some(cursor));
            query.push(sql.sql().as_str());
            query.push(" ORDER BY occurred_at DESC, id DESC LIMIT 10");
            let plan: Vec<(i64, i64, i64, String)> = query
                .build_query_as()
                .fetch_all(&database.reader)
                .await
                .unwrap();
            let plan: Vec<_> = plan.into_iter().map(|row| row.3).collect();
            assert!(
                plan.iter().any(|step| step.contains("USING INDEX")),
                "{plan:?}"
            );
            assert!(
                !plan.iter().any(|step| step.contains("TEMP B-TREE")),
                "{plan:?}"
            );
        }
        database.close().await;
    }
}
