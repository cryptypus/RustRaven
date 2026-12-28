//! Captures this computer's packets for a few seconds. Needs administrator rights and a
//! connection to the internet, from which it loads example.com.
//! `cargo test -p rustraven-runtime --test live_packets -- --ignored --nocapture`

#![allow(clippy::unwrap_used)]

use std::{path::PathBuf, process::Command, time::Duration};

use rustraven_core::Timestamp;
use rustraven_ipc::{
    PacketStartRequest, Request, Response, TrafficItemRequest, TrafficListRequest,
};
use rustraven_runtime::{ConfigStore, DataPaths, Logging, Runtime};

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs administrator rights and the internet"]
async fn packets_of_a_web_request_are_captured() {
    let temporary = tempfile::tempdir().unwrap();
    let folder = std::env::var_os("RUSTRAVEN_LIVE_DATA")
        .map_or_else(|| temporary.path().to_owned(), PathBuf::from);
    let paths = DataPaths::new(&folder);
    let config = ConfigStore::open(paths.config_file());
    let logging = Logging::start(&paths.log_dir(), config.current().logging.level);
    let runtime = Runtime::start(paths, config, logging).await.unwrap();

    let start = Request::PacketStart(PacketStartRequest {
        source: None,
        megabytes: 50,
    });
    let Response::PacketStart(status) = runtime.handle(start).await.unwrap() else {
        panic!()
    };
    let session = status.running.unwrap().session;
    tokio::time::sleep(Duration::from_secs(1)).await;
    for address in ["https://example.com/", "http://example.com/"] {
        let curl = Command::new("curl.exe")
            .args(["-s", "-o", "NUL", "-m", "10", address])
            .status();
        assert!(curl.unwrap().success());
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    let Response::PacketStatus(status) = runtime.handle(Request::PacketStatus).await.unwrap()
    else {
        panic!()
    };
    println!("{:?}", status.running);
    runtime.handle(Request::PacketStop).await.unwrap();

    let list = async |filter: &str| {
        let request = TrafficListRequest {
            session,
            filter: filter.to_owned(),
            after: 0,
        };
        let Response::PacketList(page) =
            runtime.handle(Request::PacketList(request)).await.unwrap()
        else {
            panic!()
        };
        page
    };
    let all = list("").await;
    let hello = list("process:curl.exe host:example.com protocol:tls").await;
    let first = hello
        .packets
        .first()
        .expect("the encrypted request was seen");
    println!("{} packets, the first of curl: {first:#?}", all.total);
    assert!(first.outgoing && first.info.contains("example.com"));
    let age = Timestamp::now().as_micros() - first.time.as_micros();
    assert!(
        (0..60_000_000).contains(&age),
        "the time is off by {age} µs"
    );
    let answers = list("process:curl.exe direction:in").await.packets;
    assert!(!answers.is_empty(), "answers belong to the same connection");
    let plain = list("process:curl.exe protocol:http").await.packets;
    assert!(plain.iter().any(|p| p.info.starts_with("GET / HTTP/1.1")));
    assert!(plain.iter().any(|p| p.info.starts_with("HTTP/1.1 200")));

    let request = TrafficItemRequest {
        session,
        id: first.index,
    };
    let Response::PacketGet(detail) = runtime.handle(Request::PacketGet(request)).await.unwrap()
    else {
        panic!()
    };
    println!("{:#?}\non {}", detail.flow, detail.interface);
    // Each packet is listed once, although it passes several parts of Windows.
    let same = list(&format!("connection:{}", first.flow.unwrap())).await;
    let hellos = same.packets.iter().filter(|p| p.info == first.info);
    assert_eq!(hellos.count(), 1);
    runtime.shutdown().await.unwrap();
}
