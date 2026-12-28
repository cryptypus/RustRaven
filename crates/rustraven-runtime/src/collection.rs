//! Which collectors exist and how they follow the settings.

use std::{path::Path, sync::Arc};

use rustraven_core::{CollectionConfig, Config, ProcessKey};
use rustraven_etw::Etw;
use rustraven_eventlog::EventLog;
use rustraven_files::FileCollector;
use rustraven_process::{ConnectionCollector, ProcessCollector, ProcessSnapshot};
use rustraven_registry::RegistryCollector;
use rustraven_services::ServiceCollector;
use rustraven_storage::{Database, EventSink, ProcessRecord, StorageError};
use rustraven_telemetry::{Collector, CollectorStatus, Telemetry};
use sha2::{Digest, Sha256};

pub(crate) struct Collection {
    telemetry: Arc<Telemetry>,
}

/// Windows shares tracing sessions between all programs by name. Each data folder has its
/// own, so RustRaven can run with two of them, and finds the session of a crashed run.
fn trace_session(data_folder: &Path) -> String {
    let path = data_folder.to_string_lossy().to_lowercase();
    let digest = Sha256::digest(path.as_bytes());
    format!(
        "RustRaven {:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3]
    )
}

impl Collection {
    pub(crate) fn new(
        sink: EventSink,
        database: Database,
        config: &CollectionConfig,
        data_folder: &Path,
    ) -> Self {
        let collectors: Vec<Arc<dyn Collector>> = vec![
            Arc::new(ProcessCollector),
            event_log(config),
            Arc::new(
                Etw::new(trace_session(data_folder))
                    .with_details(rustraven_process::add_start_details),
            ),
            Arc::new(ConnectionCollector),
            Arc::new(ServiceCollector),
            registry(config),
            files(config),
        ];
        Self {
            telemetry: Arc::new(Telemetry::new(collectors, sink, database)),
        }
    }

    pub(crate) fn start(&self, config: &CollectionConfig) {
        for collector in self.telemetry.status() {
            if !config.is_disabled(&collector.id) {
                self.telemetry.start(&collector.id);
            }
        }
    }

    pub(crate) fn status(&self) -> Vec<CollectorStatus> {
        self.telemetry.status()
    }

    pub(crate) fn exists(&self, id: &str) -> bool {
        self.telemetry.status().iter().any(|c| c.id == id)
    }

    /// Brings the collectors in line with changed settings. Blocks for up to a second.
    pub(crate) fn apply(&self, before: &Config, after: &Config) {
        let (before, after) = (&before.collection, &after.collection);
        if before.channels != after.channels {
            self.telemetry.replace(event_log(after));
        }
        if before.registry_keys != after.registry_keys {
            self.telemetry.replace(registry(after));
        }
        if before.folders != after.folders {
            self.telemetry.replace(files(after));
        }
        for collector in self.telemetry.status() {
            let id = &collector.id;
            match (before.is_disabled(id), after.is_disabled(id)) {
                (false, true) => self.telemetry.stop(id),
                (true, false) => self.telemetry.start(id),
                _ => true,
            };
        }
    }

    /// Blocks for up to a second.
    pub(crate) fn stop(&self) {
        self.telemetry.stop_all();
    }
}

fn event_log(config: &CollectionConfig) -> Arc<dyn Collector> {
    Arc::new(EventLog::new(config.channels.clone()))
}

fn registry(config: &CollectionConfig) -> Arc<dyn Collector> {
    Arc::new(RegistryCollector::new(config.registry_keys.clone()))
}

fn files(config: &CollectionConfig) -> Arc<dyn Collector> {
    Arc::new(FileCollector::new(config.folders.clone()))
}

/// Remembers the processes that are running now. Those that started before RustRaven
/// have no event of their own.
pub(crate) async fn record_running(
    database: &Database,
    snapshot: &ProcessSnapshot,
) -> Result<(), StorageError> {
    let records: Vec<_> = snapshot
        .processes
        .iter()
        .filter_map(|process| {
            let parent = match process.parent {
                rustraven_process::Parent::Running { key } => Some(key),
                rustraven_process::Parent::Ended { pid } => Some(ProcessKey {
                    pid,
                    created_filetime: None,
                }),
                rustraven_process::Parent::None => None,
            };
            Some(ProcessRecord {
                key: process.key,
                name: process.name.clone(),
                path: match &process.path {
                    rustraven_platform::ImagePath::Known { path } => Some(path.clone()),
                    _ => None,
                },
                command_line: None,
                user: None,
                parent_name: parent
                    .filter(|key| key.created_filetime.is_some())
                    .and_then(|key| snapshot.processes.iter().find(|p| p.key == key))
                    .map(|parent| parent.name.clone()),
                parent,
                started_at: process.created_at?,
                ended_at: None,
                last_seen_at: snapshot.taken_at,
            })
        })
        .collect();
    database.record_processes(&records).await
}
