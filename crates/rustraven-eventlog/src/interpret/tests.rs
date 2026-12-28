use serde_json::json;

use super::*;
use crate::record::tests::xml;

fn meaning(provider: &str, id: u32, data: &[(&str, &str)]) -> Meaning {
    let data: String = data
        .iter()
        .map(|(name, value)| format!("<Data Name='{name}'>{value}</Data>"))
        .collect();
    let data = format!("<EventData>{data}</EventData>");
    interpret(&Record::parse(&xml(provider, id, &data)).unwrap())
}

#[track_caller]
fn check(meaning: &Meaning, kind: EventKind, pid: u32, expected: &[(&str, Value)]) {
    assert_eq!(meaning.kind, kind);
    assert_eq!(meaning.process.unwrap().pid, pid);
    for (name, value) in expected {
        assert_eq!(meaning.fields.get(*name), Some(value), "{name}");
        assert!(name.starts_with(f::DATA_PREFIX) || f::ALL.contains(name));
    }
}

#[test]
fn other_records_stay_log_records_with_all_their_fields() {
    let meaning = meaning("Other", 4688, &[("NewProcessId", "0x10"), ("X", "1")]);
    let expected = [
        (f::LOG_CHANNEL, json!("System")),
        (f::LOG_COMPUTER, json!("pc")),
        (f::USER_SID, json!("S-1-5-18")),
        (f::PROCESS_PID, json!(1220)),
        ("data.NewProcessId", json!("0x10")),
        ("data.X", json!("1")),
    ];
    check(&meaning, EventKind::LogRecord, 1220, &expected);
    assert_eq!(meaning.fields.len(), expected.len());
}

#[test]
fn audited_processes_are_not_mistaken_for_the_process_that_logged_them() {
    let start = [
        ("SubjectUserName", "ada"),
        ("SubjectDomainName", "PC"),
        ("NewProcessId", "0x12d4"),
        ("NewProcessName", r"C:\Windows\System32\cmd.exe"),
        ("ProcessId", "0x64"),
        ("CommandLine", "cmd /c dir"),
        ("TargetUserName", "-"),
        ("TargetDomainName", "-"),
        ("ParentProcessName", r"C:\Windows\explorer.exe"),
    ];
    let expected = [
        (f::PROCESS_NAME, json!("cmd.exe")),
        (f::PROCESS_COMMAND_LINE, json!("cmd /c dir")),
        (f::PROCESS_USER, json!(r"PC\ada")),
        (f::PARENT_PID, json!(100)),
        (f::PARENT_NAME, json!("explorer.exe")),
    ];
    let meaning_ = meaning(SECURITY, 4688, &start);
    check(&meaning_, EventKind::ProcessCreated, 0x12d4, &expected);

    let end = [
        ("SubjectUserName", "ada"),
        ("Status", "0xc0000005"),
        ("ProcessId", "0x12d4"),
        ("ProcessName", r"C:\a.exe"),
    ];
    let expected = [
        (f::PROCESS_EXIT_CODE, json!(0xc000_0005u32)),
        (f::PROCESS_USER, json!("ada")),
    ];
    let meaning_ = meaning(SECURITY, 4689, &end);
    check(&meaning_, EventKind::ProcessTerminated, 0x12d4, &expected);
}

#[test]
fn service_changes_are_recognised() {
    let installed = [
        ("ServiceName", "Demo"),
        ("ImagePath", r"C:\demo.exe"),
        ("StartType", "demand start"),
    ];
    let meaning_ = meaning(SERVICES, 7045, &installed);
    assert_eq!(meaning_.kind, EventKind::ServiceChanged);
    // The record comes from the service manager, not from the service.
    assert_eq!(meaning_.process, None);
    assert_eq!(meaning_.fields[f::SERVICE_START], "manual");
    assert_eq!(meaning_.fields[f::SERVICE_CHANGE], "created");

    let changed = [
        ("param1", "Demo Service"),
        ("param2", "auto start"),
        ("param3", "désactivé"),
        ("param4", "Demo"),
    ];
    let meaning_ = meaning(SERVICES, 7040, &changed);
    assert_eq!(meaning_.fields[f::SERVICE_NAME], "Demo");
    assert_eq!(meaning_.fields[f::SERVICE_CHANGE], "start");
    assert_eq!(meaning_.fields.get(f::SERVICE_START), None);
}

#[test]
fn sysmon_records_use_the_shared_names() {
    let process = ("ProcessId", "42");
    let image = ("Image", r"C:\a\app.exe");

    let created = meaning(
        SYSMON,
        1,
        &[
            process,
            image,
            ("Hashes", "MD5=00,SHA256=ABCD"),
            ("ParentProcessId", "7"),
        ],
    );
    let expected = [
        (f::PROCESS_NAME, json!("app.exe")),
        (f::FILE_SHA256, json!("abcd")),
        (f::PARENT_PID, json!(7)),
    ];
    check(&created, EventKind::ProcessCreated, 42, &expected);

    let loaded = [
        process,
        ("ImageLoaded", r"C:\a\x.dll"),
        ("Signed", "true"),
        ("SignatureStatus", "Expired"),
        ("Signature", "Somebody"),
    ];
    let expected = [
        (f::FILE_NAME, json!("x.dll")),
        (f::FILE_SIGNED, json!(false)),
        (f::FILE_SIGNER, json!("Somebody")),
    ];
    check(
        &meaning(SYSMON, 7, &loaded),
        EventKind::ImageLoaded,
        42,
        &expected,
    );

    let dns = [
        process,
        ("QueryName", "example.org"),
        (
            "QueryResults",
            "type:  5 x.example.org;::ffff:192.0.2.1;2001:db8::1;",
        ),
    ];
    let expected = [(f::DNS_ADDRESSES, json!("192.0.2.1, 2001:db8::1"))];
    check(
        &meaning(SYSMON, 22, &dns),
        EventKind::DnsQuery,
        42,
        &expected,
    );

    assert_eq!(
        meaning(SYSMON, 5, &[process]).kind,
        EventKind::ProcessTerminated
    );
    assert_eq!(meaning(SYSMON, 11, &[process]).kind, EventKind::FileChanged);
    assert_eq!(meaning(SYSMON, 255, &[]).kind, EventKind::LogRecord);
}

#[test]
fn an_accepted_connection_has_its_ends_the_right_way_round() {
    let ends = [
        ("ProcessId", "42"),
        ("Protocol", "tcp"),
        ("SourceIp", "192.0.2.9"),
        ("SourcePort", "50000"),
        ("DestinationIp", "10.0.0.1"),
        ("DestinationPort", "3389"),
    ];
    for (initiated, local, remote) in [("true", 50_000, 3389), ("false", 3389, 50_000)] {
        let mut data = ends.to_vec();
        data.push(("Initiated", initiated));
        let expected = [
            (f::LOCAL_PORT, json!(local)),
            (f::REMOTE_PORT, json!(remote)),
        ];
        let meaning = meaning(SYSMON, 3, &data);
        check(&meaning, EventKind::NetworkConnection, 42, &expected);
    }
}

#[test]
fn registry_names_are_split_into_key_and_value() {
    let process = ("ProcessId", "42");
    let set = [
        process,
        ("EventType", "SetValue"),
        ("TargetObject", r"HKLM\SOFTWARE\Demo\(Default)"),
        ("Details", "DWORD (0x1)"),
    ];
    let expected = [
        (f::REGISTRY_KEY, json!(r"HKEY_LOCAL_MACHINE\SOFTWARE\Demo")),
        (f::REGISTRY_VALUE, json!("")),
        (f::REGISTRY_CHANGE, json!("modified")),
        (f::REGISTRY_NEW, json!("DWORD (0x1)")),
    ];
    check(
        &meaning(SYSMON, 13, &set),
        EventKind::RegistryChanged,
        42,
        &expected,
    );

    let key = [
        process,
        ("EventType", "DeleteKey"),
        ("TargetObject", r"HKU\S-1-5-18\Demo"),
    ];
    let meaning = meaning(SYSMON, 12, &key);
    let expected = [
        (f::REGISTRY_KEY, json!(r"HKEY_USERS\S-1-5-18\Demo")),
        (f::REGISTRY_CHANGE, json!("deleted")),
    ];
    check(&meaning, EventKind::RegistryChanged, 42, &expected);
    assert_eq!(meaning.fields.get(f::REGISTRY_VALUE), None);
}

#[test]
fn a_programs_own_rating_never_raises_an_alarm() {
    assert_eq!(severity(1), Severity::Low);
    assert_eq!(severity(2), Severity::Low);
    for level in [0, 3, 4, 5, 255] {
        assert_eq!(severity(level), Severity::Info);
    }
}
