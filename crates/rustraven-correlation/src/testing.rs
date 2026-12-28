use rustraven_core::{EventKind, EventSource, ProcessKey, Severity, StoredEvent, Timestamp};
use serde_json::Value;

pub fn event(
    id: i64,
    kind: EventKind,
    process: Option<(u32, Option<u64>)>,
    fields: Value,
) -> StoredEvent {
    StoredEvent {
        id,
        kind,
        severity: Severity::Info,
        source: EventSource {
            collector: "test".into(),
            provider: "test".into(),
            event_id: 1,
        },
        occurred_at: Timestamp::from_micros(id * 1_000_000),
        recorded_at: Timestamp::from_micros(id * 1_000_000),
        process: process.map(|(pid, created_filetime)| ProcessKey {
            pid,
            created_filetime,
        }),
        summary: format!("event {id}"),
        normalized: fields,
        raw: None,
    }
}
