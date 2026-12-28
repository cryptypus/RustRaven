//! Runs every collector on this computer for a few seconds and shows what they report.
//! `cargo test -p rustraven-runtime --test live -- --ignored --nocapture`

#![allow(clippy::unwrap_used)]

use std::{process::Command, time::Duration};

use rustraven_ipc::{EventsRequest, Request, Response};
use rustraven_runtime::{ConfigStore, DataPaths, Logging, Runtime};
use rustraven_storage::EventFilter;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "depends on this computer"]
async fn collectors_record_what_happens_here() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::new(folder.path());
    // The Security log needs administrator rights, and says so without them.
    std::fs::write(
        paths.config_file(),
        "[collection]\nchannels = [\"System\", \"Application\", \"Security\"]\n",
    )
    .unwrap();
    let config = ConfigStore::open(paths.config_file());
    assert_eq!(config.current().collection.channels.len(), 3);
    let logging = Logging::start(&paths.log_dir(), config.current().logging.level);
    let runtime = Runtime::start(paths, config, logging).await.unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    let marker = format!("rustraven-{}", std::process::id());
    let mut child = Command::new("cmd.exe")
        .args(["/c", &format!("echo {marker} & ping -n 4 127.0.0.1 >nul")])
        .spawn()
        .unwrap();
    child.wait().unwrap();
    // Too short for the process list. Only tracing, which needs administrator rights, sees it.
    Command::new("whoami.exe").output().unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;

    let Response::CollectorList(all) = runtime.handle(Request::CollectorList).await.unwrap() else {
        panic!()
    };
    for c in all {
        println!(
            "{:<24}{:?} events={} errors={} {:?}",
            c.info.name, c.state, c.events, c.errors, c.last_error
        );
    }
    let filter = EventFilter {
        text: Some(marker),
        ..Default::default()
    };
    let request = EventsRequest {
        filter,
        after: None,
        limit: 10,
    };
    let Response::EventQuery(page) = runtime.handle(Request::EventQuery(request)).await.unwrap()
    else {
        panic!()
    };
    let starts: Vec<_> = page
        .events
        .iter()
        .filter(|e| e.kind.as_str() == "process_created")
        .collect();
    println!(
        "{} start event(s), by {:?}",
        starts.len(),
        starts.first().map(|e| &e.source.collector)
    );
    assert_eq!(starts.len(), 1, "one start must be stored once");
    assert!(starts[0].normalized["process.parent_pid"] == std::process::id());
    let mut kinds = std::collections::BTreeMap::new();
    let mut brief = 0;
    let mut after = None;
    loop {
        let request = EventsRequest {
            filter: EventFilter::default(),
            after,
            limit: 1_000,
        };
        let Response::EventQuery(page) =
            runtime.handle(Request::EventQuery(request)).await.unwrap()
        else {
            panic!()
        };
        for event in &page.events {
            let source = (event.source.collector.clone(), event.kind.as_str());
            *kinds.entry(source).or_insert(0) += 1;
            let started = event.kind.as_str() == "process_created";
            brief += u32::from(started && event.normalized["process.name"] == "whoami.exe");
        }
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    if kinds.contains_key(&("etw".to_owned(), "process_created")) {
        assert_eq!(brief, 1, "tracing must see even the shortest process");
    }
    println!("{kinds:#?}\nwhoami.exe, which ends at once: {brief} start event(s)");
    let stopping = std::time::Instant::now();
    runtime.shutdown().await.unwrap();
    println!("stopped in {:?}", stopping.elapsed());
}
