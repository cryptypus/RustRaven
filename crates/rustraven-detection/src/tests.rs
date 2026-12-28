use rustraven_core::{EventKind, EventSource, ProcessKey, Severity, StoredEvent, Timestamp};
use serde_json::{Value, json};

use crate::{Detector, Rule, builtin_rules, check, evaluate};

mod examples;

const SECOND: i64 = 1_000_000;

fn event(id: i64, kind: EventKind, normalized: Value) -> StoredEvent {
    let number = |name: &str| normalized.get(name).and_then(Value::as_u64).unwrap_or(1) as u32;
    let provider = normalized.get("provider").and_then(Value::as_str);
    StoredEvent {
        id,
        kind,
        severity: Severity::Info,
        source: EventSource {
            collector: "synthetic".into(),
            provider: provider.unwrap_or("test").into(),
            event_id: number("number"),
        },
        occurred_at: Timestamp::from_micros(id * SECOND),
        recorded_at: Timestamp::from_micros(id * SECOND),
        process: Some(ProcessKey {
            pid: number("process.pid"),
            created_filetime: Some(1),
        }),
        summary: "synthetic".into(),
        normalized,
        raw: None,
    }
}

fn rule(id: &str) -> Rule {
    let rules = builtin_rules().unwrap();
    rules.into_iter().find(|r| r.info().id == id).unwrap()
}

/// Events that each single-event rule must report, and similar ones it must not.
#[test]
fn built_in_rules_find_what_they_describe_and_nothing_similar() {
    use EventKind::{
        LogRecord, NetworkConnection, ProcessCreated, RegistryChanged, ServiceChanged,
    };
    let run = r"HKEY_CURRENT_USER\SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
    let logon = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon";
    let cases = [
        (
            "autorun-value-changed",
            RegistryChanged,
            json!({"registry.key": run, "registry.change": "created", "registry.value": "x"}),
            json!({"registry.key": run, "registry.change": "deleted", "registry.value": "x"}),
        ),
        (
            "browser-starts-downloaded-program",
            ProcessCreated,
            json!({"process.parent_name": "Chrome.exe", "process.path": r"C:\Users\a\Downloads\b.exe"}),
            json!({"process.parent_name": "chrome.exe", "process.path": r"C:\Program Files\b.exe"}),
        ),
        (
            "event-log-cleared",
            LogRecord,
            json!({"log.channel": "Security", "number": 1102}),
            json!({"log.channel": "Application", "number": 1102}),
        ),
        (
            "office-starts-script-host",
            ProcessCreated,
            json!({"process.parent_name": "WINWORD.EXE", "process.name": "cmd.exe"}),
            json!({"process.parent_name": "explorer.exe", "process.name": "cmd.exe"}),
        ),
        (
            "powershell-encoded-command",
            ProcessCreated,
            json!({"process.name": "powershell.exe", "process.command_line": "powershell -nop -enc AAAA"}),
            json!({"process.name": "powershell.exe", "process.command_line": "powershell -ExecutionPolicy Bypass"}),
        ),
        (
            "script-host-connects-out",
            NetworkConnection,
            json!({"process.name": "wscript.exe", "network.remote_address": "203.0.113.4"}),
            json!({"process.name": "wscript.exe", "network.remote_address": "192.168.1.4"}),
        ),
        (
            "security-service-disabled",
            ServiceChanged,
            json!({"service.name": "WinDefend", "service.change": "start", "service.start": "disabled"}),
            json!({"service.name": "Spooler", "service.change": "start", "service.start": "disabled"}),
        ),
        (
            "service-in-user-folder",
            ServiceChanged,
            json!({"service.change": "created", "service.path": r"C:\Users\a\x.exe"}),
            json!({"service.change": "created", "service.path": r"C:\Program Files\x.exe"}),
        ),
        (
            "sign-in-program-changed",
            RegistryChanged,
            json!({"registry.key": logon, "registry.value": "Shell", "registry.change": "modified"}),
            json!({"registry.key": logon, "registry.value": "Other", "registry.change": "modified"}),
        ),
        (
            "system-name-outside-system-folder",
            ProcessCreated,
            json!({"process.name": "svchost.exe", "process.path": r"C:\Users\a\svchost.exe"}),
            json!({"process.name": "svchost.exe", "process.path": r"C:\Windows\System32\svchost.exe"}),
        ),
        (
            "system-tool-with-web-address",
            ProcessCreated,
            json!({"process.name": "certutil.exe", "process.command_line": "certutil -f https://a.example/b"}),
            json!({"process.name": "certutil.exe", "process.command_line": "certutil -hashfile a"}),
        ),
    ];
    let more = examples::EXAMPLES.iter().map(|(id, kind, yes, no)| {
        let read = |text| serde_json::from_str(text).unwrap();
        (*id, *kind, read(yes), read(no))
    });
    for (id, kind, yes, no) in cases.into_iter().chain(more) {
        let rule = rule(id);
        let found = evaluate(&rule, &[event(1, kind, yes)]);
        assert_eq!(found.len(), 1, "{id} missed its example");
        assert!(
            !found[0].matched.is_empty() && !found[0].severity_reason.is_empty(),
            "{id}"
        );
        assert_eq!(found[0].event_ids, [1]);
        assert!(
            evaluate(&rule, &[event(1, kind, no)]).is_empty(),
            "{id} is too broad"
        );
    }
}

#[test]
fn counts_fire_once_when_enough_events_are_close_together() {
    let failed = |id, user: &str| {
        let fields =
            json!({"log.channel": "Security", "number": 4625, "data.TargetUserName": user});
        event(id, EventKind::LogRecord, fields)
    };
    let rule = rule("many-failed-logons");
    let burst: Vec<_> = (0..15).map(|n| failed(n, "a")).collect();
    assert_eq!(evaluate(&rule, &burst).len(), 1);
    let slow: Vec<_> = (0..15).map(|n| failed(n * 60, "a")).collect();
    assert!(evaluate(&rule, &slow).is_empty());
    let spread: Vec<_> = (0..15).map(|n| failed(n, &n.to_string())).collect();
    assert!(evaluate(&rule, &spread).is_empty());
}

#[test]
fn sequences_need_the_same_process() {
    let start = event(
        1,
        EventKind::ProcessCreated,
        json!({"process.pid": 7, "process.name": "powershell.exe", "process.parent_name": "winword.exe",
            "process.command_line": "powershell -w hidden -c x"}),
    );
    let connect = |pid| {
        let fields = json!({"process.pid": pid, "process.name": "powershell.exe",
            "network.remote_address": "203.0.113.4"});
        event(5, EventKind::NetworkConnection, fields)
    };
    let hidden = rule("hidden-powershell-connects-out");
    let found = evaluate(&hidden, &[start.clone(), connect(7)]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].event_ids, [1, 5]);
    assert!(evaluate(&hidden, &[start.clone(), connect(8)]).is_empty());

    let word = event(
        0,
        EventKind::ProcessCreated,
        json!({"process.pid": 3, "process.name": "WINWORD.EXE"}),
    );
    let mut child = start;
    child.normalized["process.parent_pid"] = json!(3);
    child.normalized["process.parent_filetime"] = json!("1");
    let office = rule("office-child-connects-out");
    let chain = [word.clone(), child.clone(), connect(7)];
    assert_eq!(evaluate(&office, &chain).len(), 1);
    child.normalized["process.parent_filetime"] = json!("2");
    let other = [word, child, connect(7)];
    assert!(evaluate(&office, &other).is_empty(), "the PID was reused");
}

#[test]
fn mistakes_name_their_line_and_suggest_a_fix() {
    let (_, good) = crate::BUILTIN
        .iter()
        .find(|(id, _)| *id == "autorun-value-changed")
        .unwrap();
    assert!(check(good).is_empty(), "{:?}", check(good));
    let line = good
        .lines()
        .position(|l| l.contains("operator: exists"))
        .unwrap() as u32
        + 1;
    let found = check(&good.replace("operator: exists", "operator: exsits"));
    assert!(
        found.iter().any(|d| d.is_error() && d.line == line),
        "{found:?}"
    );
    assert!(
        found.iter().any(|d| d.message.contains("exists")),
        "{found:?}"
    );
}

#[test]
fn damaged_rules_never_panic() {
    for (_, text) in crate::BUILTIN {
        for (end, _) in text.char_indices().step_by(7) {
            check(&text[..end]);
            check(&format!("{}\t: [{{&a *a", &text[..end]));
        }
    }
}

#[test]
fn replaying_events_gives_the_same_findings_and_keeps_up() {
    let events: Vec<_> = (0..50_000)
        .map(|n| {
            let fields = json!({"process.pid": n % 500, "process.name": "a.exe",
                "process.path": r"C:\Users\a\Downloads\a.exe", "process.parent_name": "chrome.exe",
                "process.parent_pid": n % 3, "process.command_line": "a.exe --flag"});
            let mut event = event(n, EventKind::ProcessCreated, fields);
            event.occurred_at = Timestamp::from_micros(n * SECOND / 100);
            event
        })
        .collect();
    let replay = || {
        let mut detector = Detector::new(builtin_rules().unwrap());
        let found: Vec<_> = events.iter().flat_map(|e| detector.observe(e)).collect();
        assert!(
            detector.held() < 20_000,
            "memory use must be bounded: {}",
            detector.held()
        );
        found
    };
    let started = std::time::Instant::now();
    let first = replay();
    let rate = events.len() as f64 / started.elapsed().as_secs_f64();
    println!("{rate:.0} events/s with all built-in rules");
    assert!(first.len() >= events.len());
    assert_eq!(first, replay());
}
