//! Follows stored events and derives process history and alerts from them.
//!
//! Events are read from the database by position, not passed along in memory. Nothing is
//! skipped when many arrive at once, and after a restart the pipeline continues where it
//! was.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rustraven_core::{EventKind, ProcessKey, StoredEvent, fields};
use rustraven_detection::{Detector, Finding};
use rustraven_storage::{Database, NewAlert, ProcessRecord, StorageError};
use tokio::{sync::watch, task::JoinHandle};

use crate::{intelligence::Intelligence, rules::RuleBook};

const BOOKMARK: &str = "runtime:evaluated";
const BATCH: u32 = 500;

/// Rules in use, with their state, and what else events are compared with.
pub(crate) struct Analysis {
    detector: Mutex<Detector>,
    pub(crate) intelligence: Intelligence,
    error: Mutex<Option<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Analysis {
    pub(crate) fn new(rules: &RuleBook, intelligence: Intelligence) -> Self {
        Self {
            detector: Mutex::new(Detector::new(rules.active())),
            intelligence,
            error: Mutex::default(),
        }
    }

    /// Uses changed rules from now on. Counts and sequences start over.
    pub(crate) fn set_rules(&self, rules: &RuleBook) {
        *lock(&self.detector) = Detector::new(rules.active());
    }

    /// Why the latest evaluation failed, if it did.
    pub(crate) fn error(&self) -> Option<String> {
        lock(&self.error).clone()
    }

    async fn evaluate(
        &self,
        database: &Database,
        events: &[StoredEvent],
    ) -> Result<(), StorageError> {
        let history: Vec<_> = events.iter().filter_map(process_record).collect();
        if !history.is_empty() {
            database.record_processes(&history).await?;
        }
        for event in events {
            let mut findings = lock(&self.detector).observe(event);
            findings.extend(self.intelligence.observe(event));
            for finding in findings {
                if let Some(alert) = database.add_alert(&new_alert(&finding)?).await? {
                    tracing::info!(id = alert.id, rule = %alert.rule_id, "alert raised");
                }
            }
        }
        Ok(())
    }
}

fn new_alert(finding: &Finding) -> Result<NewAlert, StorageError> {
    Ok(NewAlert {
        rule_id: finding.rule_id.clone(),
        rule_name: finding.rule_name.clone(),
        severity: finding.severity,
        confidence: finding.confidence,
        summary: finding.summary.clone(),
        occurred_at: finding.occurred_at,
        event_ids: finding.event_ids.clone(),
        entities: finding.entities.clone(),
        finding: serde_json::to_value(finding).map_err(|e| StorageError::Refused(e.to_string()))?,
    })
}

/// What an event about the start or end of a process adds to its history.
fn process_record(event: &StoredEvent) -> Option<ProcessRecord> {
    let ended = match event.kind {
        EventKind::ProcessCreated => false,
        EventKind::ProcessTerminated => true,
        _ => return None,
    };
    let key = event.process.filter(|key| key.created_filetime.is_some())?;
    let text = |name: &str| {
        let value = event.normalized.get(name)?.as_str()?;
        (!value.is_empty()).then(|| value.to_owned())
    };
    let parent = event
        .normalized
        .get(fields::PARENT_PID)
        .and_then(serde_json::Value::as_u64)
        .and_then(|pid| u32::try_from(pid).ok())
        .map(|pid| ProcessKey {
            pid,
            created_filetime: text(fields::PARENT_FILETIME).and_then(|t| t.parse().ok()),
        });
    Some(ProcessRecord {
        key,
        name: text(fields::PROCESS_NAME).unwrap_or_else(|| format!("process {}", key.pid)),
        path: text(fields::PROCESS_PATH),
        command_line: text(fields::PROCESS_COMMAND_LINE),
        user: text(fields::PROCESS_USER),
        parent,
        parent_name: text(fields::PARENT_NAME),
        started_at: key.created_at()?,
        ended_at: ended.then_some(event.occurred_at),
        last_seen_at: event.occurred_at,
    })
}

/// Runs until the writer stops, then evaluates what is left. Returns once the position is
/// fixed, so that every event stored after that is evaluated.
pub(crate) async fn start(
    database: Database,
    analysis: Arc<Analysis>,
    mut stored: watch::Receiver<i64>,
) -> Result<JoinHandle<()>, StorageError> {
    let mut position = first_position(&database).await?;
    Ok(tokio::spawn(async move {
        loop {
            let result = catch_up(&database, &analysis, &mut position).await;
            if let Err(error) = &result {
                tracing::error!(%error, "could not evaluate events");
            }
            let failed = result.is_err();
            *lock(&analysis.error) = result.err().map(|e| e.to_string());
            if failed {
                // Tried again with the next events. The position was not moved.
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
            if stored.changed().await.is_err() {
                if let Err(error) = catch_up(&database, &analysis, &mut position).await {
                    tracing::warn!(%error, "the latest events are evaluated at the next start");
                }
                return;
            }
        }
    }))
}

/// Continues after the last evaluated event. The first time, existing events are left
/// alone: raising alerts about the past is what testing a rule is for.
async fn first_position(database: &Database) -> Result<i64, StorageError> {
    let saved = database.bookmark(BOOKMARK).await?;
    match saved.and_then(|value| value.parse().ok()) {
        Some(position) => Ok(position),
        None => {
            let position = database.latest_event().await?;
            // Saved at once, so that events stored before a crash are not taken for old ones.
            database
                .set_bookmark(BOOKMARK, &position.to_string())
                .await?;
            Ok(position)
        }
    }
}

async fn catch_up(
    database: &Database,
    analysis: &Analysis,
    position: &mut i64,
) -> Result<(), StorageError> {
    loop {
        let events = database.events_after(*position, BATCH).await?;
        let Some(last) = events.last() else {
            return Ok(());
        };
        analysis.evaluate(database, &events).await?;
        *position = last.id;
        database
            .set_bookmark(BOOKMARK, &position.to_string())
            .await?;
    }
}
