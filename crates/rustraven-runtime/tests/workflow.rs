//! From an event to an exported report, with synthetic events.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{fs, path::Path, time::Duration};

use rustraven_core::{
    EntityKind, EventKind, EventSource, NewEvent, ProcessKey, Severity, Timestamp,
};
use rustraven_ipc::*;
use rustraven_runtime::{ConfigStore, DataPaths, Logging, Runtime};
use rustraven_storage::{Alert, AlertFilter, AlertStatus, EventFilter, InvestigationStatus};
use serde_json::json;

async fn start(root: &Path) -> Runtime {
    let paths = DataPaths::new(root);
    let mut config = ConfigStore::open(paths.config_file());
    config.disable_collection();
    let logging = Logging::start(&paths.log_dir(), config.current().logging.level);
    Runtime::start(paths, config, logging).await.unwrap()
}

macro_rules! ask {
    ($runtime:expr, $name:ident $(($params:expr))?) => {
        match $runtime.handle(Request::$name $(($params))?).await.unwrap() {
            Response::$name(result) => result,
            other => panic!("unexpected answer {other:?}"),
        }
    };
}

/// Word starts PowerShell with an encoded command.
fn suspicious_start(pid: u32) -> NewEvent {
    let key = ProcessKey {
        pid,
        created_filetime: Some(134_000_000_000_000_000 + u64::from(pid)),
    };
    NewEvent {
        kind: EventKind::ProcessCreated,
        severity: Severity::Info,
        source: EventSource {
            collector: "synthetic".into(),
            provider: "RustRaven-Test".into(),
            event_id: 1,
        },
        occurred_at: Timestamp::now(),
        process: Some(key),
        summary: "powershell.exe started".into(),
        normalized: json!({
            "process.pid": pid,
            "process.name": "powershell.exe",
            "process.path": r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
            "process.command_line": "powershell -nop -enc <script>",
            "process.parent_pid": 5,
            "process.parent_filetime": "133999999999999999",
            "process.parent_name": "WINWORD.EXE",
        }),
        raw: Some("<Event/>".into()),
        dedup_key: Some(format!("process-start:{pid}")),
    }
}

async fn alerts_when(runtime: &Runtime, count: usize) -> Vec<Alert> {
    let request = AlertsRequest {
        filter: AlertFilter::default(),
        limit: 10,
    };
    for _ in 0..200 {
        let alerts = ask!(runtime, AlertList(request.clone()));
        if alerts.len() >= count {
            return alerts;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no alert was raised");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_becomes_an_alert_an_investigation_and_a_report() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    runtime
        .events()
        .submit(suspicious_start(700))
        .await
        .unwrap();

    let alerts = alerts_when(&runtime, 2).await;
    let mut rules: Vec<_> = alerts.iter().map(|a| a.rule_id.as_str()).collect();
    rules.sort_unstable();
    assert_eq!(
        rules,
        ["office-starts-script-host", "powershell-encoded-command"]
    );
    assert_eq!(ask!(runtime, SystemStatus).new_alerts, 2);

    let alert = ask!(runtime, AlertGet(IdRequest { id: alerts[0].id }));
    assert_eq!(alert.events.len(), 1);
    let finding = &alert.alert.finding;
    assert!(!finding["matched"].as_array().unwrap().is_empty());
    assert!(!finding["severity_reason"].as_str().unwrap().is_empty());
    let incidents = ask!(runtime, AlertIncidents);
    assert_eq!(
        incidents[0].alerts.len(),
        2,
        "the same process connects them"
    );

    let status = AlertStatusRequest {
        id: alerts[0].id,
        status: AlertStatus::Investigating,
    };
    ask!(runtime, AlertStatus(status));
    let new = NewInvestigation {
        name: "Case <1>".into(),
        description: String::new(),
    };
    let id = ask!(runtime, InvestigationCreate(new)).id;
    let add = |source| EvidenceRequest {
        investigation: id,
        source,
    };
    let key = alert.events[0].process.unwrap();
    for source in [
        EvidenceSource::Alert { id: alerts[0].id },
        EvidenceSource::Event {
            id: alert.events[0].id,
        },
        EvidenceSource::Process { key },
    ] {
        ask!(runtime, EvidenceAdd(add(source)));
    }
    let event = EvidenceSource::Event {
        id: alert.events[0].id,
    };
    let again = runtime.handle(Request::EvidenceAdd(add(event))).await;
    assert_eq!(again.unwrap_err().code, ErrorCode::Conflict);
    ask!(
        runtime,
        NoteSave(NoteRequest {
            investigation: id,
            note: None,
            text: "Checked".into(),
        })
    );

    let detail = ask!(runtime, InvestigationGet(IdRequest { id }));
    assert_eq!(detail.investigation.evidence.len(), 3);
    assert!(
        detail
            .graph
            .nodes
            .iter()
            .any(|n| n.entity.label == "WINWORD.EXE")
    );

    let export = InvestigationExport {
        id,
        folder: folder.path().display().to_string(),
    };
    let result = ask!(runtime, InvestigationExport(export));
    let report = fs::read_to_string(Path::new(&result.folder).join("report.html")).unwrap();
    assert!(report.contains("WINWORD.EXE") && !report.contains("<script>"));
    let verify = FolderRequest {
        folder: result.folder.clone(),
    };
    assert!(ask!(runtime, ExportVerify(verify.clone())).intact);
    fs::write(Path::new(&result.folder).join("report.html"), "changed").unwrap();
    assert!(!ask!(runtime, ExportVerify(verify)).intact);

    ask!(
        runtime,
        InvestigationUpdate(InvestigationChange {
            id,
            name: "Case".into(),
            description: "Done".into(),
            status: InvestigationStatus::Closed,
        })
    );
    runtime.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_can_be_changed_tested_and_switched() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    let id = "powershell-encoded-command".to_owned();
    ask!(
        runtime,
        RuleSwitch(SwitchRequest {
            id: "office-starts-script-host".into(),
            enabled: false,
        })
    );
    let detail = ask!(runtime, RuleGet(RuleRequest { id: id.clone() }));
    let changed = detail.source.replace("severity: ", "severity: critical # ");
    let source = RuleSource { source: changed };
    assert!(
        ask!(runtime, RuleCheck(source.clone()))
            .iter()
            .all(|d| !d.is_error())
    );
    assert_eq!(
        ask!(runtime, RuleSave(source.clone())).origin,
        RuleOrigin::Changed
    );

    runtime
        .events()
        .submit(suspicious_start(701))
        .await
        .unwrap();
    let alerts = alerts_when(&runtime, 1).await;
    assert_eq!((alerts.len(), alerts[0].severity), (1, Severity::Critical));
    let test = RuleTest {
        source: source.source,
        since: Timestamp::now().saturating_sub(Duration::from_secs(60)),
    };
    let result = ask!(runtime, RuleTest(test));
    assert_eq!((result.findings.len(), result.events), (1, 1));

    ask!(runtime, RuleDelete(RuleRequest { id: id.clone() }));
    let detail = ask!(runtime, RuleGet(RuleRequest { id: id.clone() }));
    assert_eq!(detail.info.origin, RuleOrigin::BuiltIn);
    assert_eq!(ask!(runtime, RuleVersions(RuleRequest { id })).len(), 1);
    let broken = RuleSource {
        source: "id: [".into(),
    };
    let refused = runtime.handle(Request::RuleSave(broken)).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidInput);
    runtime.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn events_left_over_from_a_crash_are_evaluated_at_the_next_start() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    runtime.shutdown().await.unwrap();
    // Stored without a running pipeline, as if RustRaven had ended in between.
    let paths = DataPaths::new(folder.path());
    let database = rustraven_storage::Database::open(paths.database_file())
        .await
        .unwrap();
    let config = (&ConfigStore::open(paths.config_file()).current().storage).into();
    let writer = rustraven_storage::EventWriter::start(database.clone(), config);
    writer.sink().submit(suspicious_start(702)).await.unwrap();
    writer.shutdown().await.unwrap();
    database.close().await;

    let runtime = start(folder.path()).await;
    assert_eq!(alerts_when(&runtime, 2).await.len(), 2);
    runtime.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn listed_addresses_raise_an_alert_and_search_finds_everything() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = start(folder.path()).await;
    let list = folder.path().join("list.txt");
    fs::write(&list, "203.0.113[.]77\n").unwrap();
    let path = list.display().to_string();
    let lists = ask!(runtime, IndicatorImport(FileRequest { path }));
    assert_eq!(lists[0].indicators, 1);
    let mut event = suspicious_start(703);
    event.kind = EventKind::NetworkConnection;
    event.normalized = json!({"network.remote_address": "203.0.113.77", "process.name": "a.exe"});
    runtime.events().submit(event).await.unwrap();
    assert_eq!(alerts_when(&runtime, 1).await[0].rule_id, "indicator");

    let search = |query: &str| SearchRequest {
        query: query.into(),
        limit: 10,
    };
    assert_eq!(
        ask!(runtime, SearchRun(search("203.0.113.77")))
            .events
            .len(),
        1
    );
    assert_eq!(
        ask!(runtime, SearchRun(search("rule:indicator severity:high")))
            .alerts
            .len(),
        1
    );
    let entity = rustraven_core::EntityRef::named(EntityKind::Address, "203.0.113.77");
    let graph = ask!(runtime, GraphAround(GraphRequest { entity, depth: 2 }));
    assert!(
        graph
            .nodes
            .iter()
            .any(|n| n.entity.kind == EntityKind::Alert)
    );
    let filter = EventFilter {
        min_severity: Some(Severity::High),
        ..Default::default()
    };
    let request = EventsRequest {
        filter,
        after: None,
        limit: 10,
    };
    assert!(ask!(runtime, EventQuery(request)).events.is_empty());
    runtime.shutdown().await.unwrap();
}
