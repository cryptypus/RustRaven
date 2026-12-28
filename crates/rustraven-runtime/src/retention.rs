use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use rustraven_core::{ConfigStore, Timestamp};
use rustraven_storage::Database;
use rustraven_traffic::packets::Captures;
use tokio::task::JoinHandle;

const INTERVAL: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Applies the retention setting at startup and then hourly.
pub(crate) struct RetentionTask {
    task: JoinHandle<()>,
    error: Arc<Mutex<Option<String>>>,
}

impl RetentionTask {
    pub(crate) fn start(
        database: Database,
        captures: Arc<Captures>,
        config: Arc<ConfigStore>,
    ) -> Self {
        let error = Arc::new(Mutex::new(None));
        let last_error = Arc::clone(&error);
        let task = tokio::spawn(async move {
            loop {
                // While the file is broken the default retention is in use. The user may
                // have chosen to keep events longer, so nothing may be deleted.
                let outcome = if config.problem().is_some() {
                    tracing::warn!("retention is paused until the settings file is repaired");
                    Ok(())
                } else {
                    let days = config.current().storage.event_retention_days;
                    apply(&database, &captures, days).await
                };
                *last_error.lock().unwrap_or_else(PoisonError::into_inner) = outcome.err();
                tokio::time::sleep(INTERVAL).await;
            }
        });
        Self { task, error }
    }

    /// Why the most recent run failed, if it did.
    pub(crate) fn error(&self) -> Option<String> {
        self.error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Deletion is transactional per batch, so stopping midway is safe.
    pub(crate) async fn stop(self) {
        self.task.abort();
        // The only possible error is the cancellation requested above.
        let _ = self.task.await;
    }
}

async fn apply(database: &Database, captures: &Arc<Captures>, days: u32) -> Result<(), String> {
    if days == 0 {
        return Ok(());
    }
    let cutoff = Timestamp::now().saturating_sub(DAY * days);
    if let Err(error) = database.delete_processes_before(cutoff).await {
        tracing::error!(%error, "could not delete old process history");
        return Err(error.to_string());
    }
    if let Err(error) = database.delete_http_sessions_before(cutoff).await {
        tracing::error!(%error, "could not delete old HTTP sessions");
        return Err(error.to_string());
    }
    let files = Arc::clone(captures);
    let deleted = tokio::task::spawn_blocking(move || files.delete_before(cutoff)).await;
    if let Ok(Err(error)) = deleted {
        tracing::error!(%error, "could not delete old packet captures");
        return Err(error.to_string());
    }
    match database.delete_events_before(cutoff).await {
        Ok(0) => Ok(()),
        Ok(deleted) => {
            tracing::info!(deleted, days, "retention removed old events");
            Ok(())
        }
        Err(error) => {
            tracing::error!(%error, "retention failed");
            Err(error.to_string())
        }
    }
}
