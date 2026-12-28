#![allow(clippy::unwrap_used)]

use rustraven_core::{
    EntityKind, EntityRef, EventKind, EventSource, NewEvent, ProcessKey, Severity, Timestamp,
};
use rustraven_storage::{
    AlertFilter, AlertStatus, Database, EntityFilter, EventFilter, EventWriter,
    InvestigationStatus, NewAlert, NewEvidence, ProcessRecord, SavedSearch, StorageError,
    WriterConfig,
};
use serde_json::json;
use tempfile::TempDir;

async fn open() -> (TempDir, Database) {
    let folder = tempfile::tempdir().unwrap();
    let database = Database::open(folder.path().join("test.db")).await.unwrap();
    (folder, database)
}

fn key(pid: u32) -> ProcessKey {
    ProcessKey {
        pid,
        created_filetime: Some(u64::from(pid) * 10),
    }
}

fn event(n: i64, normalized: serde_json::Value) -> NewEvent {
    NewEvent {
        kind: EventKind::ProcessCreated,
        severity: Severity::Info,
        source: EventSource {
            collector: "synthetic".into(),
            provider: "test".into(),
            event_id: n as u32,
        },
        occurred_at: Timestamp::from_micros(n),
        process: Some(key(n as u32)),
        summary: format!("Started number {n}"),
        normalized,
        raw: None,
        dedup_key: None,
    }
}

async fn store(database: &Database, events: Vec<NewEvent>) {
    let config = WriterConfig {
        queue_capacity: 1_024,
        batch_size: 64,
    };
    let writer = EventWriter::start(database.clone(), config);
    for event in events {
        writer.sink().submit(event).await.unwrap();
    }
    writer.shutdown().await.unwrap();
}

async fn ids(database: &Database, filter: EventFilter) -> Vec<i64> {
    let page = database.events(&filter, None, 100).await.unwrap();
    page.events.into_iter().map(|e| e.id).collect()
}

#[tokio::test]
async fn events_are_found_by_words_and_by_entity() {
    let (_folder, database) = open().await;
    let events = vec![
        event(
            1,
            json!({"process.name": "alpha.exe", "process.path": r"C:\Tools\alpha.exe"}),
        ),
        event(
            2,
            json!({"process.name": "beta.exe", "file.path": r"c:\tools\ALPHA.exe"}),
        ),
        event(3, json!({"process.name": "gamma.exe"})),
    ];
    store(&database, events).await;
    let text = |t: &str| EventFilter {
        text: Some(t.into()),
        ..Default::default()
    };
    assert_eq!(ids(&database, text("alpha")).await, [2, 1]);
    assert_eq!(ids(&database, text("gam number")).await, [3]);
    // Search syntax and quotation marks are ordinary text.
    for hostile in ["\"", "a OR b", "words:x", "NEAR(", "*", "-1"] {
        ids(&database, text(hostile)).await;
    }
    let entity = |kind, id: &str| EventFilter {
        entity: Some(EntityFilter {
            kind,
            id: id.into(),
        }),
        ..Default::default()
    };
    let file = entity(EntityKind::File, r"c:\tools\alpha.exe");
    assert_eq!(ids(&database, file).await, [2, 1]);
    assert_eq!(
        ids(&database, entity(EntityKind::Process, "3:30")).await,
        [3]
    );
}

#[tokio::test]
async fn retention_keeps_events_of_alerts_and_cleans_up_the_rest() {
    let (_folder, database) = open().await;
    store(&database, (1..=20).map(|n| event(n, json!({}))).collect()).await;
    database.add_alert(&alert(&[5])).await.unwrap().unwrap();
    let deleted = database
        .delete_events_before(Timestamp::from_micros(100))
        .await
        .unwrap();
    assert_eq!(deleted, 19);
    assert_eq!(ids(&database, EventFilter::default()).await, [5]);
    let text = EventFilter {
        text: Some("number".into()),
        ..Default::default()
    };
    assert_eq!(ids(&database, text).await, [5]);
    assert!(
        database
            .check_integrity()
            .await
            .unwrap()
            .problems
            .is_empty()
    );
}

fn alert(events: &[i64]) -> NewAlert {
    NewAlert {
        rule_id: "T-1".into(),
        rule_name: "Test".into(),
        severity: Severity::High,
        confidence: 60,
        summary: "Something".into(),
        occurred_at: Timestamp::from_micros(5),
        event_ids: events.to_vec(),
        entities: vec![EntityRef::process(key(5), "a.exe")],
        finding: json!({"why": "because"}),
    }
}

#[tokio::test]
async fn an_alert_is_raised_once_for_the_same_events() {
    let (_folder, database) = open().await;
    let first = database.add_alert(&alert(&[2, 1])).await.unwrap().unwrap();
    assert_eq!(database.add_alert(&alert(&[1, 2, 2])).await.unwrap(), None);
    database.add_alert(&alert(&[3])).await.unwrap().unwrap();
    assert_eq!(database.new_alert_count().await.unwrap(), 2);

    database
        .set_alert_status(first.id, AlertStatus::FalsePositive)
        .await
        .unwrap();
    let new = AlertFilter {
        statuses: vec![AlertStatus::New],
        entity: Some(EntityFilter {
            kind: EntityKind::Process,
            id: "5:50".into(),
        }),
        ..Default::default()
    };
    assert_eq!(database.alerts(&new, 10).await.unwrap().len(), 1);
    assert_eq!(
        database.alert(first.id).await.unwrap().status,
        AlertStatus::FalsePositive
    );
    let missing = database.set_alert_status(999, AlertStatus::Closed).await;
    assert!(matches!(missing, Err(StorageError::Missing(_))));
}

#[tokio::test]
async fn evidence_is_a_copy_that_cannot_be_changed_unnoticed() {
    let (_folder, database) = open().await;
    let id = database.create_investigation(" Case ", "").await.unwrap();
    let evidence = NewEvidence {
        kind: "event".into(),
        title: "Start".into(),
        source: "synthetic".into(),
        occurred_at: Some(Timestamp::from_micros(1)),
        content: json!({"a": 1}),
    };
    database.add_evidence(id, &evidence).await.unwrap();
    let again = database.add_evidence(id, &evidence).await;
    assert!(matches!(again, Err(StorageError::Exists(_))));
    database.save_note(id, None, "first").await.unwrap();

    let case = database.investigation(id).await.unwrap();
    assert_eq!(case.summary.name, "Case");
    assert!(case.evidence[0].intact);
    let note = case.notes[0].id;
    database.save_note(id, Some(note), "second").await.unwrap();

    let outside = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(database.path()),
    )
    .await
    .unwrap();
    let change = "UPDATE evidence SET content = '{\"a\": 2}'";
    assert!(sqlx::query(change).execute(&outside).await.is_err());
    // Someone who removes the protection is still noticed.
    sqlx::query("DROP TRIGGER evidence_unchangeable")
        .execute(&outside)
        .await
        .unwrap();
    sqlx::query(change).execute(&outside).await.unwrap();
    let case = database.investigation(id).await.unwrap();
    assert!(!case.evidence[0].intact);
    assert_eq!(case.notes[0].text, "second");

    database
        .update_investigation(id, "Case", "done", InvestigationStatus::Closed)
        .await
        .unwrap();
    assert_eq!(database.investigations().await.unwrap()[0].evidence, 1);
    database.delete_investigation(id).await.unwrap();
    assert!(database.investigation(id).await.is_err());
}

#[tokio::test]
async fn process_history_completes_what_is_known() {
    let (_folder, database) = open().await;
    let started = ProcessRecord {
        key: key(5),
        name: "a.exe".into(),
        path: Some(r"C:\a.exe".into()),
        command_line: None,
        user: None,
        parent: Some(key(1)),
        parent_name: Some("p.exe".into()),
        started_at: Timestamp::from_micros(1),
        ended_at: None,
        last_seen_at: Timestamp::from_micros(1),
    };
    let ended = ProcessRecord {
        path: None,
        parent: None,
        command_line: Some("a.exe -x".into()),
        ended_at: Some(Timestamp::from_micros(9)),
        last_seen_at: Timestamp::from_micros(9),
        ..started.clone()
    };
    database.record_processes(&[started]).await.unwrap();
    assert!(
        database
            .ended_processes("", Timestamp::from_micros(0), 10)
            .await
            .unwrap()
            .is_empty()
    );
    database.record_processes(&[ended]).await.unwrap();
    let record = database.process(key(5)).await.unwrap().unwrap();
    assert_eq!(record.path.as_deref(), Some(r"C:\a.exe"));
    assert_eq!(record.command_line.as_deref(), Some("a.exe -x"));
    assert_eq!(database.recorded_children(key(1)).await.unwrap().len(), 1);
    assert_eq!(
        database
            .ended_processes("A.EXE", Timestamp::from_micros(0), 10)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn rules_keep_their_versions() {
    let (_folder, database) = open().await;
    for source in ["one", "two", "two"] {
        database.save_rule("T-1", source).await.unwrap();
    }
    let versions = database.rule_versions("T-1").await.unwrap();
    let sources: Vec<_> = versions.iter().map(|v| v.source.as_str()).collect();
    assert_eq!(sources, ["two", "one"]);
    database.delete_rule("T-1").await.unwrap();
    assert!(database.user_rules().await.unwrap().is_empty());
    assert_eq!(database.rule_versions("T-1").await.unwrap().len(), 2);
    database.switch_rule("T-2", false).await.unwrap();
    assert_eq!(
        database.rule_switches().await.unwrap(),
        [("T-2".to_owned(), false)]
    );
    let search = SavedSearch {
        name: "x".into(),
        query: "port:443".into(),
    };
    database.save_search(&search).await.unwrap();
    assert_eq!(database.saved_searches().await.unwrap(), [search]);
}
