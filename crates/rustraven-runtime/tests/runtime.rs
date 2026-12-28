#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{fs, path::Path, time::Duration};

use rustraven_core::{Config, EventKind, EventSource, NewEvent, Severity, Theme, Timestamp};
use rustraven_ipc::{
    ConsoleRequest, ErrorCode, FileRequest, NameRequest, ProblemSource, Request, Response,
    SearchRequest, SystemStatus,
};
use rustraven_runtime::{ConfigStore, DataPaths, Logging, Runtime};

/// Logging is process-wide, so only the first test to get here owns it. The others see
/// the "already set up" problem, which is the same path as a real logging failure.
async fn start(root: &Path) -> Runtime {
    let paths = DataPaths::new(root);
    let mut config = ConfigStore::open(paths.config_file());
    // What happens on this computer meanwhile must not affect the tests.
    config.disable_collection();
    let logging = Logging::start(&paths.log_dir(), config.current().logging.level);
    Runtime::start(paths, config, logging).await.unwrap()
}

async fn status(runtime: &Runtime) -> SystemStatus {
    match runtime.handle(Request::SystemStatus).await.unwrap() {
        Response::SystemStatus(status) => *status,
        other => panic!("unexpected response {other:?}"),
    }
}

fn event(occurred_at: Timestamp) -> NewEvent {
    NewEvent {
        kind: EventKind::LogRecord,
        severity: Severity::Info,
        source: EventSource {
            collector: "synthetic".into(),
            provider: "RustRaven-Test".into(),
            event_id: 1,
        },
        occurred_at,
        process: None,
        summary: "synthetic".into(),
        normalized: serde_json::json!({}),
        raw: None,
        dedup_key: None,
    }
}

#[tokio::test]
async fn status_reports_this_machine_and_an_empty_database() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    let status = status(&runtime).await;
    assert!(status.host.is_some());
    assert!(status.elevated.is_some());
    assert!(!status.capabilities.is_empty());
    assert_eq!(status.database.events, 0);
    assert!(status.database.schema_version >= 1);
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn events_queued_at_shutdown_are_there_after_a_restart() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    let sink = runtime.events();
    for _ in 0..1_000 {
        sink.submit(event(Timestamp::now())).await.unwrap();
    }
    runtime.shutdown().await.unwrap();

    let runtime = start(folder.path()).await;
    assert_eq!(status(&runtime).await.database.events, 1_000);
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn saved_settings_apply_after_a_restart() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    let mut config = Config::default();
    config.appearance.theme = Theme::Light;
    runtime
        .handle(Request::ConfigUpdate(config.clone()))
        .await
        .unwrap();
    runtime.shutdown().await.unwrap();

    let runtime = start(folder.path()).await;
    match runtime.handle(Request::ConfigGet).await.unwrap() {
        Response::ConfigGet(view) => assert_eq!(view.config.appearance, config.appearance),
        other => panic!("unexpected response {other:?}"),
    }
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn invalid_settings_are_refused_with_a_reason() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    let mut config = Config::default();
    config.storage.event_retention_days = 99_999;
    let error = runtime
        .handle(Request::ConfigUpdate(config))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(
        error.message.contains("event_retention_days"),
        "{}",
        error.message
    );
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_broken_config_file_is_reported_and_kept() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("config.toml");
    fs::write(&file, "broken [").unwrap();
    let runtime = start(folder.path()).await;

    let problems = status(&runtime).await.problems;
    assert!(
        problems
            .iter()
            .any(|p| p.source == ProblemSource::Configuration),
        "{problems:?}"
    );
    let error = runtime
        .handle(Request::ConfigUpdate(Config::default()))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ConfigNeedsRepair);
    assert_eq!(fs::read_to_string(&file).unwrap(), "broken [");
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn retention_runs_at_startup_and_zero_disables_it() {
    for (days, expected) in [(30, 1), (0, 2)] {
        let folder = tempfile::tempdir().unwrap();
        fs::write(
            folder.path().join("config.toml"),
            format!("[storage]\nevent_retention_days = {days}\n"),
        )
        .unwrap();
        let runtime = start(folder.path()).await;
        let old = Timestamp::now().saturating_sub(Duration::from_secs(31 * 86_400));
        runtime.events().submit(event(old)).await.unwrap();
        runtime
            .events()
            .submit(event(Timestamp::now()))
            .await
            .unwrap();
        runtime.shutdown().await.unwrap();

        let runtime = start(folder.path()).await;
        // Retention runs in the background, so give it time to act, or to wrongly act.
        let mut events = 0;
        for _ in 0..50 {
            events = status(&runtime).await.database.events;
            if days != 0 && events == expected {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(events, expected, "retention of {days} days");
        runtime.shutdown().await.unwrap();
    }
}

/// The defaults delete old events. A typo in the file must not trigger that for someone
/// who had chosen to keep everything.
#[tokio::test]
async fn a_broken_config_file_pauses_retention_until_it_is_repaired() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("config.toml");
    fs::write(&file, "[storage]\nevent_retention_days = 0\n").unwrap();
    let runtime = start(folder.path()).await;
    let old = Timestamp::now().saturating_sub(Duration::from_secs(31 * 86_400));
    runtime.events().submit(event(old)).await.unwrap();
    runtime.shutdown().await.unwrap();

    fs::write(&file, "[storage]\nevent_retention_days = 0 oops\n").unwrap();
    let runtime = start(folder.path()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(status(&runtime).await.database.events, 1);

    fs::write(&file, "[storage]\nevent_retention_days = 0\n").unwrap();
    match runtime.handle(Request::ConfigGet).await.unwrap() {
        Response::ConfigGet(view) => {
            assert_eq!(view.problem, None);
            assert_eq!(view.config.storage.event_retention_days, 0);
        }
        other => panic!("unexpected response {other:?}"),
    }
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn an_unusable_database_stops_startup_with_the_path() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::new(folder.path());
    fs::create_dir(paths.database_file()).unwrap();
    let config = ConfigStore::open(paths.config_file());
    let logging = Logging::start(&paths.log_dir(), config.current().logging.level);
    let error = Runtime::start(paths.clone(), config, logging)
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains(&paths.database_file().display().to_string()),
        "{error}"
    );
}

async fn console(runtime: &Runtime, line: &str) -> (bool, String) {
    let request = ConsoleRequest { line: line.into() };
    match runtime.handle(Request::ConsoleRun(request)).await.unwrap() {
        Response::ConsoleRun(output) => (output.success, output.text),
        other => panic!("unexpected response {other:?}"),
    }
}

#[tokio::test]
async fn console_commands_call_real_functions() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    let pid = std::process::id();
    for (line, expected) in [
        ("help".to_owned(), "process inspect"),
        ("status".to_owned(), "Security event log"),
        ("RustRaven process list".to_owned(), "PARENT"),
        (format!("process inspect {pid}"), "Children"),
        ("database status".to_owned(), "rustraven.db"),
        ("database check".to_owned(), "No damage found"),
        ("config show".to_owned(), "30 days"),
    ] {
        let (success, text) = console(&runtime, &line).await;
        assert!(success && text.contains(expected), "{line}: {text}");
    }
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn console_mistakes_fail_and_never_reach_a_shell() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    for line in [
        "whoami",
        "process inspect abc",
        "process inspect",
        "status & whoami",
    ] {
        let (success, text) = console(&runtime, line).await;
        assert!(!success, "{line}: {text}");
    }
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn search_finds_this_process() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    let search = |query: String| Request::SearchRun(SearchRequest { query, limit: 10 });
    match runtime
        .handle(search(format!("pid:{}", std::process::id())))
        .await
        .unwrap()
    {
        Response::SearchRun(results) => assert_eq!(results.total_processes, 1),
        other => panic!("unexpected response {other:?}"),
    }
    let error = runtime.handle(search("hash:1".into())).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn files_and_hardware_are_read_through_requests() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    let request = |path: &str| FileRequest { path: path.into() };
    let this = std::env::current_exe().unwrap().display().to_string();
    match runtime
        .handle(Request::FileProperties(request(&this)))
        .await
        .unwrap()
    {
        Response::FileProperties(properties) => assert!(properties.executable.is_some()),
        other => panic!("unexpected response {other:?}"),
    }
    let missing = runtime
        .handle(Request::FileHash(request(r"C:\no\such.exe")))
        .await;
    assert_eq!(missing.unwrap_err().code, ErrorCode::NotFound);
    let relative = runtime
        .handle(Request::FileReveal(request("notes.txt")))
        .await;
    assert_eq!(relative.unwrap_err().code, ErrorCode::InvalidInput);
    match runtime.handle(Request::HardwareRead).await.unwrap() {
        Response::HardwareRead(report) => {
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            assert!(!report.volumes.is_empty());
        }
        other => panic!("unexpected response {other:?}"),
    }
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn workspace_errors_have_specific_codes() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    runtime
        .handle(Request::WorkspaceOpen(Default::default()))
        .await
        .unwrap();
    let delete = |name: &str| Request::WorkspaceDelete(NameRequest { name: name.into() });
    let error = runtime.handle(delete("Default")).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict);
    let error = runtime.handle(delete("Other")).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    runtime.shutdown().await.unwrap();
}
