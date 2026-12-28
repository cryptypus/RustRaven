//! Measures storage with a large event count. Run with:
//! `cargo test --release -p rustraven-storage --test throughput -- --ignored --nocapture`

#![allow(clippy::unwrap_used)]

use std::time::Instant;

use rustraven_core::{EventKind, EventSource, NewEvent, Severity, Timestamp};
use rustraven_storage::{Database, EventFilter, EventWriter, WriterConfig};

const EVENTS: i64 = 200_000;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "measurement, not a correctness test"]
async fn write_and_page_through_many_events() {
    let folder = tempfile::tempdir().unwrap();
    let database = Database::open(folder.path().join("test.db")).await.unwrap();
    let config = WriterConfig {
        queue_capacity: 16_384,
        batch_size: 512,
    };
    let writer = EventWriter::start(database.clone(), config);
    let sink = writer.sink();

    let started = Instant::now();
    for n in 0..EVENTS {
        sink.submit(event(n)).await.unwrap();
    }
    writer.shutdown().await.unwrap();
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "wrote {EVENTS} events in {seconds:.2} s ({:.0}/s)",
        EVENTS as f64 / seconds
    );

    let filter = EventFilter {
        min_severity: Some(Severity::High),
        ..Default::default()
    };
    for (name, filter) in [
        ("all events", EventFilter::default()),
        ("rare severity", filter),
    ] {
        let started = Instant::now();
        let page = database.events(&filter, None, 100).await.unwrap();
        println!(
            "{name}: page of {} in {:?}",
            page.events.len(),
            started.elapsed()
        );
    }
    let started = Instant::now();
    let stats = database.stats().await.unwrap();
    println!(
        "stats in {:?}, {} MB",
        started.elapsed(),
        stats.size_bytes / 1_048_576
    );
    assert_eq!(stats.events, EVENTS);
}

fn event(n: i64) -> NewEvent {
    NewEvent {
        kind: EventKind::ProcessCreated,
        // One event in ten thousand is severe.
        severity: if n % 10_000 == 0 {
            Severity::High
        } else {
            Severity::Info
        },
        source: EventSource {
            collector: "synthetic".into(),
            provider: "RustRaven-Test".into(),
            event_id: 1,
        },
        occurred_at: Timestamp::from_micros(n),
        process: None,
        summary: format!("synthetic process {n} started"),
        normalized: serde_json::json!({ "image": r"C:\Windows\System32\example.exe", "n": n }),
        raw: Some("<Event><System/><EventData/></Event>".repeat(8)),
        dedup_key: Some(n.to_string()),
    }
}
