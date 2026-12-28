//! Evidence, and exporting investigations.
//!
//! The interface only names what to add. The content is read here, from the database or
//! from Windows, at the moment it is added.

use std::path::Path;

use rustraven_core::{Severity, StoredEvent, Timestamp};
use rustraven_forensics::{MANIFEST, Manifest, Report, ReportEvidence, render_html, sha256};
use rustraven_ipc::{EvidenceSource, ExportResult, InvestigationDetail};
use rustraven_storage::{
    Alert, Database, Evidence, InvestigationStatus, NewEvidence, StorageError,
};
use serde_json::{Value, json};

use crate::{exports, graph};

fn refused(error: impl ToString) -> StorageError {
    StorageError::Refused(error.to_string())
}

fn value(content: impl serde::Serialize) -> Result<Value, StorageError> {
    serde_json::to_value(content).map_err(refused)
}

/// Reads what `source` names. Blocks while a file is read.
pub(crate) async fn collect(
    database: &Database,
    source: EvidenceSource,
) -> Result<NewEvidence, StorageError> {
    Ok(match source {
        EvidenceSource::Event { id } => {
            let event = database
                .event(id)
                .await?
                .ok_or(StorageError::Missing("the event"))?;
            NewEvidence {
                kind: "event".to_owned(),
                title: event.summary.clone(),
                source: format!("{}, event {id}", event.source.provider),
                occurred_at: Some(event.occurred_at),
                content: value(event)?,
            }
        }
        EvidenceSource::Alert { id } => {
            let alert = database.alert(id).await?;
            NewEvidence {
                kind: "alert".to_owned(),
                title: alert.rule_name.clone(),
                source: format!("Rule {}", alert.rule_id),
                occurred_at: Some(alert.occurred_at),
                content: value(alert)?,
            }
        }
        EvidenceSource::Process { key } => {
            let record = database
                .process(key)
                .await?
                .ok_or(StorageError::Missing("the record of this process"))?;
            NewEvidence {
                kind: "process".to_owned(),
                title: format!("{} ({})", record.name, key.pid),
                source: "Process history".to_owned(),
                occurred_at: Some(record.started_at),
                content: value(record)?,
            }
        }
        EvidenceSource::File { path } => {
            let content = tokio::task::spawn_blocking(move || file(Path::new(&path)))
                .await
                .map_err(refused)??;
            NewEvidence {
                kind: "file".to_owned(),
                title: content["path"].as_str().unwrap_or_default().to_owned(),
                source: "Read from the disk".to_owned(),
                occurred_at: None,
                content,
            }
        }
        EvidenceSource::Connection { connection } => {
            let open = tokio::task::spawn_blocking(rustraven_platform::connections)
                .await
                .map_err(refused)?
                .map_err(refused)?;
            // The state can change while the user decides, but the ends cannot.
            let same = |c: &&rustraven_platform::Connection| {
                (c.pid, c.protocol, &c.local, &c.remote)
                    == (
                        connection.pid,
                        connection.protocol,
                        &connection.local,
                        &connection.remote,
                    )
            };
            let found = open
                .iter()
                .find(same)
                .ok_or(StorageError::Missing("the connection"))?;
            let end = found.remote.as_ref().unwrap_or(&found.local);
            NewEvidence {
                kind: "connection".to_owned(),
                title: format!("{} port {}", end.address, end.port),
                source: format!("Open connection of process {}", found.pid),
                occurred_at: Some(Timestamp::now()),
                content: value(found)?,
            }
        }
    })
}

fn file(path: &Path) -> Result<Value, StorageError> {
    let mut content = value(rustraven_files::properties(path).map_err(refused)?)?;
    if content["folder"] == false {
        content["sha256"] = json!(rustraven_files::sha256(path).map_err(refused)?);
        content["signature"] = value(rustraven_platform::signature(path))?;
    }
    Ok(content)
}

pub(crate) async fn detail(
    database: &Database,
    id: i64,
) -> Result<InvestigationDetail, StorageError> {
    let investigation = database.investigation(id).await?;
    let (events, alerts) = sources(&investigation.evidence);
    Ok(InvestigationDetail {
        graph: graph::among(&events, &alerts),
        investigation,
    })
}

/// Events and alerts among the evidence, from the copies kept there.
fn sources(evidence: &[Evidence]) -> (Vec<StoredEvent>, Vec<Alert>) {
    let of_kind = |kind| evidence.iter().filter(move |e: &&Evidence| e.kind == kind);
    let events = of_kind("event").filter_map(|e| serde_json::from_value(e.content.clone()).ok());
    let alerts = of_kind("alert").filter_map(|e| serde_json::from_value(e.content.clone()).ok());
    (events.collect(), alerts.collect())
}

/// Writes a report, the evidence and a manifest to a new folder.
pub(crate) async fn export(
    database: &Database,
    id: i64,
    folder: &Path,
    computer: String,
) -> Result<ExportResult, StorageError> {
    let investigation = database.investigation(id).await?;
    let (events, _) = sources(&investigation.evidence);
    let gaps = database.collection_gaps().await?;
    let mut limitations = vec![
        "Only what RustRaven collected or was asked to add is included. It does not see \
         everything that happens on a computer."
            .to_owned(),
        "The manifest shows whether the exported files were changed later. It does not prove \
         who exported them or what happened before, and is not a chain of custody."
            .to_owned(),
    ];
    limitations.extend(gaps.iter().map(|gap| {
        format!(
            "{} events of the collector {} were lost in total.",
            gap.lost_events, gap.collector
        )
    }));
    let changed = investigation.evidence.iter().filter(|e| !e.intact).count();
    if changed > 0 {
        limitations.push(format!(
            "{changed} pieces of evidence no longer match their hash."
        ));
    }

    let now = Timestamp::now();
    let tool = format!("RustRaven {}", env!("CARGO_PKG_VERSION"));
    let report = Report {
        name: investigation.summary.name.clone(),
        description: investigation.summary.description.clone(),
        status: match investigation.summary.status {
            InvestigationStatus::Open => "Open".to_owned(),
            InvestigationStatus::Closed => "Closed".to_owned(),
        },
        computer,
        created_at: investigation.summary.created_at,
        exported_at: now,
        tool_version: env!("CARGO_PKG_VERSION").to_owned(),
        notes: investigation
            .notes
            .iter()
            .map(|n| (n.created_at, n.text.clone()))
            .collect(),
        relations: events
            .iter()
            .flat_map(rustraven_correlation::relations)
            .collect(),
        evidence: investigation
            .evidence
            .into_iter()
            .map(report_evidence)
            .collect(),
        limitations,
    };
    let files = vec![
        ("report.html".to_owned(), render_html(&report).into_bytes()),
        (
            "report.json".to_owned(),
            serde_json::to_vec_pretty(&report).map_err(refused)?,
        ),
    ];
    let manifest =
        serde_json::to_vec_pretty(&Manifest::new(&tool, now, &files)).map_err(refused)?;

    let target = exports::new_folder(folder, &report.name)?;
    for (name, content) in &files {
        exports::write(&target, name, content)?;
    }
    exports::write(&target, MANIFEST, &manifest)?;
    let target = target.display().to_string();
    database
        .record_export(id, &target, &sha256(&manifest))
        .await?;
    Ok(ExportResult {
        folder: target,
        files: files.len() as u32 + 1,
    })
}

fn report_evidence(evidence: Evidence) -> ReportEvidence {
    ReportEvidence {
        severity: evidence
            .content
            .get("severity")
            .filter(|_| evidence.kind == "alert")
            .and_then(|s| serde_json::from_value::<Severity>(s.clone()).ok()),
        kind: evidence.kind,
        title: evidence.title,
        source: evidence.source,
        occurred_at: evidence.occurred_at,
        collected_at: evidence.collected_at,
        sha256: evidence.sha256,
        intact: evidence.intact,
        content: evidence.content,
    }
}
