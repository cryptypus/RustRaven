#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use rustraven_core::{EventKind, EventSource, NewEvent, ProcessKey, Severity, Timestamp};
use rustraven_storage::{
    Database, EventCursor, EventFilter, EventWriter, StorageError, SubmitError, WriterConfig,
    backup_path,
};
use tempfile::TempDir;

const CONFIG: WriterConfig = WriterConfig {
    queue_capacity: 1_024,
    batch_size: 128,
};

async fn open() -> (TempDir, Database) {
    let folder = tempfile::tempdir().unwrap();
    let database = Database::open(folder.path().join("nested/test.db"))
        .await
        .unwrap();
    (folder, database)
}

/// Synthetic event; `n` sets its time, PID and identity.
fn event(n: i64) -> NewEvent {
    NewEvent {
        kind: EventKind::ProcessCreated,
        severity: Severity::Info,
        source: EventSource {
            collector: "synthetic".into(),
            provider: "RustRaven-Test".into(),
            event_id: 1,
        },
        occurred_at: Timestamp::from_micros(n),
        process: Some(ProcessKey {
            pid: n as u32,
            created_filetime: Some(u64::MAX - n as u64),
        }),
        summary: format!("event {n}"),
        normalized: serde_json::json!({ "n": n }),
        raw: Some("<Event/>".into()),
        dedup_key: Some(n.to_string()),
    }
}

async fn store(database: &Database, events: impl IntoIterator<Item = NewEvent>) {
    let writer = EventWriter::start(database.clone(), CONFIG);
    let sink = writer.sink();
    for event in events {
        sink.submit(event).await.unwrap();
    }
    writer.shutdown().await.unwrap();
}

#[tokio::test]
async fn an_event_is_read_back_exactly() {
    let (_folder, database) = open().await;
    let original = event(7);
    store(&database, [original.clone()]).await;

    let page = database
        .events(&EventFilter::default(), None, 10)
        .await
        .unwrap();
    assert_eq!(page.next, None);
    let [stored] = &page.events[..] else {
        panic!("expected one event")
    };
    assert_eq!(stored.kind, original.kind);
    assert_eq!(stored.source, original.source);
    assert_eq!(stored.occurred_at, original.occurred_at);
    assert_eq!(stored.process, original.process);
    assert_eq!(stored.normalized, original.normalized);
    assert_eq!(stored.raw, original.raw);
}

#[tokio::test]
async fn data_survives_reopening() {
    let (_folder, database) = open().await;
    store(&database, [event(1)]).await;
    let path = database.path().to_owned();
    database.close().await;

    let reopened = Database::open(path).await.unwrap();
    assert_eq!(reopened.stats().await.unwrap().events, 1);
}

#[tokio::test]
async fn importing_the_same_records_again_stores_nothing() {
    let (_folder, database) = open().await;
    store(&database, (0..10).map(event)).await;

    let writer = EventWriter::start(database.clone(), CONFIG);
    let sink = writer.sink();
    for n in 5..15 {
        sink.submit(event(n)).await.unwrap();
    }
    writer.shutdown().await.unwrap();
    assert_eq!(sink.stats().written, 5);
    assert_eq!(sink.stats().duplicates, 5);
    assert_eq!(database.stats().await.unwrap().events, 15);
}

#[tokio::test]
async fn events_without_identity_are_never_merged() {
    let (_folder, database) = open().await;
    let anonymous = NewEvent {
        dedup_key: None,
        ..event(1)
    };
    store(&database, [anonymous.clone(), anonymous]).await;
    assert_eq!(database.stats().await.unwrap().events, 2);
}

#[tokio::test]
async fn paging_visits_every_event_once_while_new_ones_arrive() {
    let (_folder, database) = open().await;
    // Many events share a timestamp, so the id must break ties.
    let shared_time = |n: i64| NewEvent {
        occurred_at: Timestamp::from_micros(n / 10),
        ..event(n)
    };
    store(&database, (0..95).map(shared_time)).await;

    let mut seen = Vec::new();
    let mut cursor: Option<EventCursor> = None;
    loop {
        let page = database
            .events(&EventFilter::default(), cursor, 10)
            .await
            .unwrap();
        seen.extend(page.events.iter().map(|e| e.id));
        store(&database, [event(1_000 + seen.len() as i64)]).await;
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
    }
    let mut unique = seen.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), 95);
    assert_eq!(seen.len(), 95);
}

#[tokio::test]
async fn filters_combine() {
    let (_folder, database) = open().await;
    let mut events: Vec<_> = (0..20).map(event).collect();
    events[3].severity = Severity::High;
    events[4].severity = Severity::Critical;
    events[4].kind = EventKind::DnsQuery;
    store(&database, events).await;

    let summaries = async |filter: EventFilter| -> Vec<String> {
        let page = database.events(&filter, None, 100).await.unwrap();
        page.events.into_iter().map(|e| e.summary).collect()
    };
    let severe = EventFilter {
        min_severity: Some(Severity::High),
        ..Default::default()
    };
    assert_eq!(summaries(severe.clone()).await, ["event 4", "event 3"]);
    assert_eq!(
        summaries(EventFilter {
            kinds: vec![EventKind::ProcessCreated],
            ..severe
        })
        .await,
        ["event 3"]
    );
    assert_eq!(
        summaries(EventFilter {
            pid: Some(9),
            ..Default::default()
        })
        .await,
        ["event 9"]
    );
    let range = EventFilter {
        from: Some(Timestamp::from_micros(5)),
        to: Some(Timestamp::from_micros(7)),
        ..Default::default()
    };
    assert_eq!(summaries(range).await, ["event 6", "event 5"]);
}

/// On the single-threaded test runtime the writer cannot run between these calls, so
/// the overflow is exact.
#[tokio::test]
async fn overflow_is_counted_and_stored_as_a_gap() {
    let (_folder, database) = open().await;
    let config = WriterConfig {
        queue_capacity: 10,
        batch_size: 4,
    };
    let writer = EventWriter::start(database.clone(), config);
    let sink = writer.sink();
    let refused = (0..25)
        .filter(|n| sink.try_submit(event(*n)) == Err(SubmitError::QueueFull))
        .count();
    assert_eq!(refused, 15);
    writer.shutdown().await.unwrap();

    let stats = database.stats().await.unwrap();
    assert_eq!((stats.events, stats.lost_events), (10, 15));
    let gaps = database.collection_gaps().await.unwrap();
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].collector, "synthetic");
    assert_eq!(gaps[0].started_at, Timestamp::from_micros(10));
    assert_eq!(gaps[0].ended_at, Timestamp::from_micros(24));
}

#[tokio::test]
async fn waiting_submitters_lose_nothing_under_backpressure() {
    let (_folder, database) = open().await;
    let config = WriterConfig {
        queue_capacity: 4,
        batch_size: 2,
    };
    let writer = EventWriter::start(database.clone(), config);
    let sink = writer.sink();
    for n in 0..200 {
        sink.submit(event(n)).await.unwrap();
    }
    writer.shutdown().await.unwrap();
    assert_eq!(sink.stats().lost, 0);
    assert_eq!(database.stats().await.unwrap().events, 200);
    assert_eq!(sink.submit(event(1)).await, Err(SubmitError::Stopped));
}

#[tokio::test]
async fn writing_resumes_after_the_database_was_locked() {
    let (_folder, database) = open().await;
    let writer = EventWriter::start(database.clone(), CONFIG);
    let sink = writer.sink();

    // Renaming the table makes every write fail until it is renamed back.
    let blocker = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(database.path()),
    )
    .await
    .unwrap();
    sqlx::query("ALTER TABLE events RENAME TO events_hidden")
        .execute(&blocker)
        .await
        .unwrap();
    sink.submit(event(1)).await.unwrap();
    wait_until(|| sink.stats().error.is_some()).await;
    assert_eq!(sink.stats().written, 0);

    sqlx::query("ALTER TABLE events_hidden RENAME TO events")
        .execute(&blocker)
        .await
        .unwrap();
    wait_until(|| sink.stats().written == 1).await;
    assert_eq!(sink.stats().error, None);
    writer.shutdown().await.unwrap();
}

#[tokio::test]
async fn shutdown_reports_events_it_could_not_write() {
    let (_folder, database) = open().await;
    let writer = EventWriter::start(database.clone(), CONFIG);
    database.close().await;
    writer.sink().submit(event(1)).await.unwrap();
    let result = tokio::time::timeout(Duration::from_secs(10), writer.shutdown())
        .await
        .unwrap();
    assert!(
        matches!(result, Err(StorageError::UnwrittenEvents { lost: 1, .. })),
        "{result:?}"
    );
}

async fn wait_until(condition: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("condition was not met in time");
}

#[tokio::test]
async fn retention_deletes_only_older_events_and_records_it() {
    let (_folder, database) = open().await;
    store(&database, (0..5_000).map(event)).await;
    let cutoff = Timestamp::from_micros(4_990);
    assert_eq!(database.delete_events_before(cutoff).await.unwrap(), 4_990);

    let stats = database.stats().await.unwrap();
    assert_eq!(stats.events, 10);
    assert_eq!(stats.oldest_event, Some(cutoff));
    assert_eq!(retention_runs(&database).await, [4_990]);

    assert_eq!(database.delete_events_before(cutoff).await.unwrap(), 0);
    assert_eq!(
        retention_runs(&database).await,
        [4_990],
        "an empty run is not recorded"
    );
}

async fn retention_runs(database: &Database) -> Vec<i64> {
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(database.path()),
    )
    .await
    .unwrap();
    sqlx::query_scalar("SELECT deleted_events FROM retention_runs")
        .fetch_all(&pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_older_database_is_copied_before_it_is_updated() {
    let folder = tempfile::tempdir().unwrap();
    let old = folder.path().join("migrations");
    std::fs::create_dir(&old).unwrap();
    for name in ["0001_foundation.sql", "0002_workspaces.sql"] {
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        std::fs::copy(source.join(name), old.join(name)).unwrap();
    }
    let path = folder.path().join("test.db");
    let options = sqlx::sqlite::SqliteConnectOptions::new().filename(&path);
    let pool = sqlx::SqlitePool::connect_with(options.create_if_missing(true))
        .await
        .unwrap();
    sqlx::migrate::Migrator::new(old.as_path())
        .await
        .unwrap()
        .run(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO workspaces (name, last_used_at) VALUES ('Kept', 1)")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let database = Database::open(&path).await.unwrap();
    assert_eq!(database.open_workspace(None).await.unwrap().name, "Kept");
    database.close().await;

    let backup = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(backup_path(&path)),
    )
    .await
    .unwrap();
    let (version, name): (i64, String) =
        sqlx::query_as("SELECT (SELECT MAX(version) FROM _sqlx_migrations), name FROM workspaces")
            .fetch_one(&backup)
            .await
            .unwrap();
    assert_eq!((version, name.as_str()), (2, "Kept"));
    backup.close().await;

    // Without an update there is nothing to copy.
    std::fs::remove_file(backup_path(&path)).unwrap();
    Database::open(&path).await.unwrap().close().await;
    assert!(!backup_path(&path).exists());
}

#[tokio::test]
async fn a_database_from_a_newer_version_is_refused() {
    let (_folder, database) = open().await;
    let path = database.path().to_owned();
    database.close().await;
    let pool =
        sqlx::SqlitePool::connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&path))
            .await
            .unwrap();
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
         VALUES (9999, 'from the future', TRUE, x'00', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;
    assert!(matches!(
        Database::open(path).await,
        Err(StorageError::NewerSchema { .. })
    ));
}

#[tokio::test]
async fn a_file_that_is_not_a_database_is_an_error_and_is_left_alone() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("test.db");
    let content = "this is a text file, not a database\n".repeat(200);
    std::fs::write(&path, &content).unwrap();
    assert!(Database::open(&path).await.is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
}

#[tokio::test]
async fn a_healthy_database_passes_the_integrity_check() {
    let (_folder, database) = open().await;
    store(&database, (0..100).map(event)).await;
    assert!(
        database
            .check_integrity()
            .await
            .unwrap()
            .problems
            .is_empty()
    );
}

#[tokio::test]
async fn activity_counts_events_by_quarter_of_an_hour() {
    let (_folder, database) = open().await;
    let writer = EventWriter::start(database.clone(), CONFIG);
    const QUARTER: i64 = 900_000_000;
    for (n, time) in [(1, 5), (2, QUARTER - 1), (3, QUARTER), (4, 3 * QUARTER)] {
        let mut event = event(n);
        event.occurred_at = Timestamp::from_micros(time);
        writer.sink().submit(event).await.unwrap();
    }
    writer.shutdown().await.unwrap();
    let since = Timestamp::from_micros(5);
    let activity = database.event_activity(since).await.unwrap();
    let counts: Vec<_> = activity.iter().map(|a| (a.from, a.events)).collect();
    assert_eq!(counts, [(0, 2), (QUARTER, 1), (3 * QUARTER, 1)]);
}
