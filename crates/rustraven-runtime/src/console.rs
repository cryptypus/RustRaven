//! The command interface behind the Terminal panel. It runs RustRaven functions only and
//! has no access to a system shell.

use rustraven_ipc::{ConsoleOutput, InvestigationExport, IpcError, Request, Response};
use rustraven_platform::{Availability, ImagePath};
use rustraven_process::{Parent, ProcessInfo};
use rustraven_storage::{AlertFilter, AlertStatus, EventFilter};
use rustraven_telemetry::CollectorState;

use crate::{Runtime, runtime::storage};

const HELP: &str = "\
status                  Computer, privileges and problems
process list [text]     Running processes, optionally filtered by name
process inspect <pid>   One process, its parent and its children
database status         Size and content of the database
database check          Look for damage in the database
config show             Current settings
workspace list          Saved workspaces
collectors              What is being recorded
events [text]           Latest events, optionally with these words
alerts                  Alerts that are not closed
rules                   Detection rules
investigations          Investigations
export <id> <folder>    Write an investigation's report to a folder
help                    This list
clear                   Empty the terminal";

pub(crate) async fn run(runtime: &Runtime, line: &str) -> ConsoleOutput {
    let result = execute(runtime, line).await;
    ConsoleOutput {
        success: result.is_ok(),
        text: result.unwrap_or_else(|message| message),
    }
}

async fn execute(runtime: &Runtime, line: &str) -> Result<String, String> {
    let mut words: Vec<&str> = line.split_whitespace().collect();
    // The command line tool will be called `rustraven`, so accept its full form here.
    if words
        .first()
        .is_some_and(|w| w.eq_ignore_ascii_case("rustraven"))
    {
        words.remove(0);
    }
    match words[..] {
        [] | ["help"] => Ok(HELP.to_owned()),
        ["status"] => status(runtime).await,
        ["process", "list"] => process_list(runtime, "").await,
        ["process", "list", filter] => process_list(runtime, filter).await,
        ["process", "inspect", pid] => process_inspect(runtime, pid).await,
        ["process", "inspect"] => Err("Usage: process inspect <pid>".to_owned()),
        ["database", "status"] => database_status(runtime).await,
        ["database", "check"] => database_check(runtime).await,
        ["config", "show"] => Ok(config_show(runtime)),
        ["workspace", "list"] => workspace_list(runtime).await,
        ["collectors"] => Ok(collectors(runtime)),
        ["events", ..] => events(runtime, &words[1..].join(" ")).await,
        ["alerts"] => alerts(runtime).await,
        ["rules"] => Ok(rules(runtime).await),
        ["investigations"] => investigations(runtime).await,
        ["export", id, ..] if words.len() > 2 => export(runtime, id, &words[2..].join(" ")).await,
        _ => Err(format!(
            "Unknown command: {}. Type help for a list.",
            words.join(" ")
        )),
    }
}

async fn status(runtime: &Runtime) -> Result<String, String> {
    let status = runtime.status().await.map_err(text)?;
    let mut lines = vec![format!("RustRaven {}", status.version)];
    if let Some(host) = status.host {
        let release = host.os_release.unwrap_or_default();
        lines.push(format!(
            "{}  {} {release} {}",
            host.computer_name, host.os_name, host.os_build
        ));
    }
    lines.push(
        match status.elevated {
            Some(true) => "Running as administrator",
            Some(false) => "Running as standard user",
            None => "Privileges unknown",
        }
        .to_owned(),
    );
    for capability in status.capabilities {
        let state = match capability.availability {
            Availability::Available => "available".to_owned(),
            Availability::AccessDenied { requirement } => format!("needs {requirement}"),
            Availability::Unknown { reason } => format!("could not check: {reason}"),
        };
        lines.push(format!("{:<24}{state}", capability.name));
    }
    match status.problems.len() {
        0 => lines.push("No problems".to_owned()),
        _ => lines.extend(
            status
                .problems
                .into_iter()
                .map(|p| format!("Problem: {}", p.message)),
        ),
    }
    Ok(lines.join("\n"))
}

async fn process_list(runtime: &Runtime, filter: &str) -> Result<String, String> {
    let snapshot = runtime.processes().await.map_err(text)?;
    let filter = filter.to_lowercase();
    let mut lines = vec![format!("{:>7}  {:>7}  NAME", "PID", "PARENT")];
    lines.extend(
        snapshot
            .processes
            .iter()
            .filter(|p| p.name.to_lowercase().contains(&filter))
            .map(|p| format!("{:>7}  {:>7}  {}", p.key.pid, parent_pid(p.parent), p.name)),
    );
    if lines.len() == 1 {
        return Err(format!("No process name contains {filter:?}"));
    }
    Ok(lines.join("\n"))
}

fn parent_pid(parent: Parent) -> String {
    match parent {
        Parent::None => String::new(),
        Parent::Running { key } => key.pid.to_string(),
        Parent::Ended { pid } => format!("({pid})"),
    }
}

async fn process_inspect(runtime: &Runtime, pid: &str) -> Result<String, String> {
    let pid = pid
        .parse()
        .map_err(|_| format!("{pid} is not a process ID"))?;
    let snapshot = runtime.processes().await.map_err(text)?;
    let process = snapshot
        .find(pid)
        .ok_or_else(|| format!("No running process has the ID {pid}"))?;
    let label = |p: &ProcessInfo| format!("{} ({})", p.name, p.key.pid);
    let parent = match process.parent {
        Parent::None => "none".to_owned(),
        Parent::Ended { pid } => format!("{pid}, no longer running"),
        Parent::Running { key } => snapshot
            .find(key.pid)
            .map_or_else(|| key.pid.to_string(), label),
    };
    let path = match &process.path {
        ImagePath::Known { path } => path.clone(),
        ImagePath::None => "none".to_owned(),
        ImagePath::AccessDenied => "access denied".to_owned(),
        ImagePath::Unknown { reason } => format!("unknown: {reason}"),
    };
    let children: Vec<_> = snapshot.children(process.key).map(label).collect();
    let children = match children.is_empty() {
        true => "none".to_owned(),
        false => children.join(", "),
    };
    Ok([
        label(process),
        format!("Path      {path}"),
        format!("Parent    {parent}"),
        format!("Children  {children}"),
        format!("Session   {}", process.session_id),
        format!("Threads   {}", process.threads),
        format!("Memory    {} KB", process.memory_bytes / 1024),
    ]
    .join("\n"))
}

async fn database_status(runtime: &Runtime) -> Result<String, String> {
    let stats = runtime
        .database()
        .stats()
        .await
        .map_err(|e| text(storage(e)))?;
    Ok([
        stats.path,
        format!("Size         {} KB", stats.size_bytes / 1024),
        format!("Events       {}", stats.events),
        format!("Lost events  {}", stats.lost_events),
        format!("Schema       {}", stats.schema_version),
    ]
    .join("\n"))
}

async fn database_check(runtime: &Runtime) -> Result<String, String> {
    let report = runtime
        .database()
        .check_integrity()
        .await
        .map_err(|e| text(storage(e)))?;
    if report.problems.is_empty() {
        Ok(format!("No damage found ({} ms)", report.duration_ms))
    } else {
        Err(report.problems.join("\n"))
    }
}

fn config_show(runtime: &Runtime) -> String {
    let view = runtime.config_view();
    let days = match view.config.storage.event_retention_days {
        0 => "forever".to_owned(),
        days => format!("{days} days"),
    };
    [
        view.path,
        format!("Keep events  {days}"),
        format!("Log detail   {}", view.config.logging.level.as_str()),
    ]
    .join("\n")
}

async fn workspace_list(runtime: &Runtime) -> Result<String, String> {
    let all = runtime
        .database()
        .workspaces()
        .await
        .map_err(|e| text(storage(e)))?;
    Ok(all
        .into_iter()
        .map(|w| w.name)
        .collect::<Vec<_>>()
        .join("\n"))
}

fn collectors(runtime: &Runtime) -> String {
    let line = |c: rustraven_telemetry::CollectorStatus| {
        let state = match c.state {
            CollectorState::Stopped => "off".to_owned(),
            CollectorState::Starting => "starting".to_owned(),
            CollectorState::Running => format!("running, {} events", c.events),
            CollectorState::Unavailable { reason } => format!("unavailable: {reason}"),
            CollectorState::Failed { reason } => format!("failed, will retry: {reason}"),
        };
        format!("{:<24}{state}", c.info.name)
    };
    let all: Vec<_> = runtime
        .collection()
        .status()
        .into_iter()
        .map(line)
        .collect();
    all.join("\n")
}

async fn events(runtime: &Runtime, words: &str) -> Result<String, String> {
    let filter = EventFilter {
        text: (!words.is_empty()).then(|| words.to_owned()),
        ..Default::default()
    };
    let page = runtime
        .database()
        .events(&filter, None, 30)
        .await
        .map_err(|e| text(storage(e)))?;
    let line = |e: rustraven_core::StoredEvent| format!("{:>8}  {:<20}{}", e.id, e.kind, e.summary);
    let lines: Vec<_> = page.events.into_iter().map(line).collect();
    if lines.is_empty() {
        Err("No events".to_owned())
    } else {
        Ok(lines.join("\n"))
    }
}

async fn alerts(runtime: &Runtime) -> Result<String, String> {
    let filter = AlertFilter {
        statuses: vec![AlertStatus::New, AlertStatus::Investigating],
        ..Default::default()
    };
    let alerts = runtime
        .database()
        .alerts(&filter, 100)
        .await
        .map_err(|e| text(storage(e)))?;
    let line = |a: rustraven_storage::Alert| {
        format!(
            "{:>6}  {:<10}{}: {}",
            a.id,
            format!("{:?}", a.severity),
            a.rule_name,
            a.summary
        )
    };
    let lines: Vec<_> = alerts.into_iter().map(line).collect();
    Ok(if lines.is_empty() {
        "No open alerts".to_owned()
    } else {
        lines.join("\n")
    })
}

async fn rules(runtime: &Runtime) -> String {
    let line = |r: rustraven_ipc::RuleSummary| {
        format!(
            "{:<4}{:<40}{}",
            if r.enabled { "on" } else { "off" },
            r.id,
            r.name
        )
    };
    let lines: Vec<_> = runtime.rules().await.list().into_iter().map(line).collect();
    lines.join("\n")
}

async fn investigations(runtime: &Runtime) -> Result<String, String> {
    let all = runtime
        .database()
        .investigations()
        .await
        .map_err(|e| text(storage(e)))?;
    let line = |i: rustraven_storage::InvestigationSummary| {
        format!(
            "{:>4}  {:?}  {} ({} pieces of evidence)",
            i.id, i.status, i.name, i.evidence
        )
    };
    let lines: Vec<_> = all.into_iter().map(line).collect();
    Ok(if lines.is_empty() {
        "No investigations".to_owned()
    } else {
        lines.join("\n")
    })
}

async fn export(runtime: &Runtime, id: &str, folder: &str) -> Result<String, String> {
    let id = id
        .parse()
        .map_err(|_| format!("{id} is not the number of an investigation"))?;
    let request = InvestigationExport {
        id,
        folder: folder.to_owned(),
    };
    // Boxed, because the console is itself reached through `handle`.
    match Box::pin(runtime.handle(Request::InvestigationExport(request)))
        .await
        .map_err(text)?
    {
        Response::InvestigationExport(result) => Ok(format!("Written to {}", result.folder)),
        _ => Err("Unexpected answer".to_owned()),
    }
}

fn text(error: IpcError) -> String {
    error.message
}
