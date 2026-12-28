//! Tests that read the event log of this computer.

use std::{collections::HashSet, process::Command, sync::Arc};

use rustraven_core::{NewEvent, Timestamp, fields};
use rustraven_storage::{Database, EventWriter, WriterConfig};
use rustraven_telemetry::{CollectorState, Telemetry, collect_for_test};

use super::*;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Every start of Windows PowerShell writes records here.
const POWERSHELL: &str = "Windows PowerShell";

fn collect(channels: &[&str], enough: impl Fn(&[NewEvent]) -> bool) -> Vec<NewEvent> {
    let log = EventLog::new(channels.iter().map(|c| c.to_string()).collect());
    let (result, events) = collect_for_test(&log, Duration::from_secs(30), enough);
    assert_eq!(result, Ok(()));
    events
}

fn start_powershell() {
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", "exit"])
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn records_of_the_last_day_are_imported_even_if_other_channels_cannot_be_read() {
    let began = Timestamp::now();
    start_powershell();
    let channels = ["RustRaven-No-Such-Channel", POWERSHELL];
    let events = collect(&channels, |events| {
        events.iter().any(|event| event.occurred_at >= began)
    });
    let oldest = began.saturating_sub(DAY + Duration::from_secs(60));
    let mut keys = HashSet::new();
    for event in &events {
        assert!(event.occurred_at >= oldest);
        assert!(keys.insert(event.dedup_key.clone().unwrap()));
        assert_eq!(event.normalized[fields::LOG_CHANNEL], POWERSHELL);
        assert!(!event.summary.is_empty() && !event.summary.contains('\n'));
        assert!(event.raw.as_deref().unwrap().starts_with("<Event"));
    }
}

#[test]
fn new_records_arrive_while_collecting() {
    let log = EventLog::new(vec![POWERSHELL.to_owned()]);
    let began = Timestamp::now().saturating_sub(Duration::from_secs(1));
    let writer = std::thread::spawn(|| {
        // Long enough for the history to be read first.
        std::thread::sleep(Duration::from_secs(3));
        start_powershell();
    });
    let after = began.saturating_sub(Duration::ZERO);
    let (result, events) = collect_for_test(&log, Duration::from_secs(30), |events| {
        events.iter().any(|event| event.occurred_at > after)
    });
    writer.join().unwrap();
    assert_eq!(result, Ok(()));
    assert!(events.iter().any(|event| event.occurred_at > after));
}

#[test]
fn without_a_readable_channel_the_collector_is_unavailable() {
    for channels in [vec![], vec!["RustRaven-No-Such-Channel".to_owned()]] {
        let log = EventLog::new(channels);
        let (result, events) = collect_for_test(&log, Duration::from_secs(5), |_| false);
        assert!(
            matches!(result, Err(CollectorError::Unavailable(_))),
            "{result:?}"
        );
        assert!(events.is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reading_continues_where_it_ended() {
    let folder = tempfile::tempdir().unwrap();
    let database = Database::open(folder.path().join("test.db")).await.unwrap();
    let config = WriterConfig {
        queue_capacity: 1024,
        batch_size: 128,
    };
    let writer = EventWriter::start(database.clone(), config);
    let log = Arc::new(EventLog::new(vec![POWERSHELL.to_owned()]));
    let telemetry = Telemetry::new(vec![log], writer.sink(), database);
    let events = || telemetry.status()[0].events;
    let started = |count: u64| {
        tokio::task::block_in_place(|| {
            start_powershell();
            assert!(telemetry.start("eventlog"));
            let deadline = Instant::now() + Duration::from_secs(20);
            while events() <= count && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            // Until nothing more arrives, so that the stop is at the end of the log.
            let mut seen = 0;
            while seen != events() {
                seen = events();
                std::thread::sleep(Duration::from_secs(1));
            }
            assert_eq!(telemetry.status()[0].state, CollectorState::Running);
            telemetry.stop("eventlog");
            seen
        })
    };
    let first = started(0);
    let second = started(first);
    let stats = writer.stats();
    writer.shutdown().await.unwrap();
    assert!(first > 0 && second > first);
    assert_eq!(stats.duplicates, 0, "records were read twice");
}

#[test]
fn channels_are_listed() {
    let channels = channels().unwrap();
    for expected in ["Application", "System", "Security"] {
        assert!(channels.iter().any(|name| name == expected));
    }
}
