use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::Duration,
};

use rustraven_core::{Config, ConfigError, ConfigStore, DataPaths, Timestamp};
use rustraven_ipc::{
    ConfigView, ErrorCode, ExtensionInfo, IpcError, LogLine, Problem, ProblemSource, SystemStatus,
};
use rustraven_platform::{
    Capability, Connection, HardwareMonitor, HardwareReport, HostInfo, PlatformError,
};
use rustraven_process::{ProcessMonitor, ProcessSnapshot};
use rustraven_storage::{Database, EventSink, EventWriter, StorageError};
use rustraven_traffic::{http::HttpInspector, packets::Captures};
use tokio::{
    sync::{RwLock, RwLockReadGuard},
    task::JoinHandle,
};

use crate::{
    Logging, LoggingError,
    collection::{self, Collection},
    extensions,
    intelligence::Intelligence,
    pipeline::{self, Analysis},
    retention::RetentionTask,
    rules::RuleBook,
    traffic::Traffic,
};

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    Storage(#[from] StorageError),
}

static PROXY_GUARD: OnceLock<PathBuf> = OnceLock::new();

/// Lets this program be started again as guard of the Windows proxy. It has to begin with
/// [`rustraven_traffic::http::run_proxy_guard`].
pub fn use_proxy_guard() {
    if let Ok(program) = std::env::current_exe() {
        let _ = PROXY_GUARD.set(program);
    }
}

/// A running RustRaven instance.
pub struct Runtime {
    paths: DataPaths,
    config: Arc<ConfigStore>,
    logging: Result<Logging, String>,
    database: Database,
    writer: EventWriter,
    retention: RetentionTask,
    started_at: Timestamp,
    /// Created on first use, because it opens counters and driver libraries.
    hardware: Arc<Mutex<Option<HardwareMonitor>>>,
    processes: Arc<Mutex<ProcessMonitor>>,
    collection: Arc<Collection>,
    analysis: Arc<Analysis>,
    rules: RwLock<RuleBook>,
    pipeline: JoinHandle<()>,
    presence: JoinHandle<()>,
    pub(crate) traffic: Traffic,
}

impl Runtime {
    /// Logging is optional: failing to write logs must not stop the application, but
    /// it is reported as a problem.
    pub async fn start(
        paths: DataPaths,
        config: ConfigStore,
        logging: Result<Logging, LoggingError>,
    ) -> Result<Self, StartError> {
        if let Some(problem) = config.problem() {
            tracing::warn!(%problem, "using default settings");
        }
        let config = Arc::new(config);
        // Logged here because the logger is flushed and dropped when this returns early.
        let database = Database::open(paths.database_file())
            .await
            .inspect_err(|error| tracing::error!(%error, "could not start"))?;
        let writer = EventWriter::start(database.clone(), (&config.current().storage).into());
        let packets = Arc::new(Captures::new(paths.root().join("captures")));
        let retention =
            RetentionTask::start(database.clone(), Arc::clone(&packets), Arc::clone(&config));
        let analysis = Arc::new(Analysis::new(&RuleBook::default(), Intelligence::default()));
        let settings = config.current();
        let collection = Arc::new(Collection::new(
            writer.sink(),
            database.clone(),
            &settings.collection,
            paths.root(),
        ));
        // Before events are evaluated, so that none passes without rules.
        let extensions = paths.root().join("extensions");
        let (_, rules) = load_library(&database, &extensions, &analysis).await?;
        let pipeline =
            pipeline::start(database.clone(), Arc::clone(&analysis), writer.stored()).await?;
        let http = HttpInspector::new(database.clone(), paths.root().join("inspection"));
        let traffic = Traffic {
            http: match PROXY_GUARD.get() {
                Some(program) => http.await?.guarded_by(program.clone()),
                None => http.await?,
            },
            packets,
        };
        let runtime = Self {
            traffic,
            processes: Arc::default(),
            presence: tokio::spawn(record_presence(database.clone())),
            rules: RwLock::new(rules),
            collection,
            analysis,
            pipeline,
            paths,
            config,
            logging: logging.map_err(|e| e.to_string()),
            database,
            writer,
            retention,
            started_at: Timestamp::now(),
            hardware: Arc::default(),
        };
        runtime.collection.start(&settings.collection);
        tracing::info!(version = env!("CARGO_PKG_VERSION"), "started");
        Ok(runtime)
    }

    /// Where collectors deliver events.
    pub fn events(&self) -> EventSink {
        self.writer.sink()
    }

    /// Uses the settings file again once the user has repaired it.
    pub(crate) async fn notice_repaired_settings(&self) {
        let before = self.config.current();
        if self.config.recover() {
            tracing::info!("the settings file was repaired");
            self.apply(before).await;
        }
    }

    pub(crate) async fn processes(&self) -> Result<ProcessSnapshot, IpcError> {
        let monitor = Arc::clone(&self.processes);
        blocking(move || {
            monitor
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
        })
        .await?
        .map_err(platform)
    }

    pub(crate) async fn hardware(&self) -> Result<HardwareReport, IpcError> {
        let monitor = Arc::clone(&self.hardware);
        blocking(move || {
            // If an earlier read panicked, its half-updated counters are replaced.
            let mut monitor = monitor.lock().unwrap_or_else(|poisoned| {
                let mut monitor = poisoned.into_inner();
                *monitor = None;
                monitor
            });
            monitor.get_or_insert_default().read()
        })
        .await
    }

    pub(crate) fn logs(&self, after: u64) -> Vec<LogLine> {
        self.logging
            .as_ref()
            .map(|l| l.lines_after(after))
            .unwrap_or_default()
    }

    pub(crate) fn database(&self) -> &Database {
        &self.database
    }

    pub(crate) async fn status(&self) -> Result<SystemStatus, IpcError> {
        let platform = blocking(PlatformStatus::read).await?;
        let writer = self.writer.stats();

        let mut problems = Vec::new();
        let mut report = |source, message: Option<String>| {
            problems.extend(message.map(|message| Problem { source, message }));
        };
        report(ProblemSource::Configuration, self.config.problem());
        report(ProblemSource::Logging, self.logging.as_ref().err().cloned());
        report(ProblemSource::Storage, writer.error.clone());
        report(ProblemSource::Retention, self.retention.error());
        report(ProblemSource::Detection, self.analysis.error());
        for problem in self.rules.read().await.problems() {
            report(ProblemSource::Detection, Some(problem.clone()));
        }
        report(ProblemSource::Platform, error_text(&platform.host));
        report(ProblemSource::Platform, error_text(&platform.elevated));

        Ok(SystemStatus {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            started_at: self.started_at,
            host: platform.host.ok(),
            elevated: platform.elevated.ok(),
            capabilities: platform.capabilities,
            database: self.database.stats().await.map_err(storage)?,
            writer,
            new_alerts: self.database.new_alert_count().await.map_err(storage)?,
            log_folder: self.paths.log_dir().display().to_string(),
            problems,
        })
    }

    pub(crate) fn config_view(&self) -> ConfigView {
        ConfigView {
            config: self.config.current(),
            path: self.config.path().display().to_string(),
            problem: self.config.problem(),
        }
    }

    pub(crate) async fn update_config(&self, config: Config) -> Result<ConfigView, IpcError> {
        let before = self.config.current();
        self.config.update(config).map_err(|error| {
            let code = match error {
                ConfigError::Invalid(_) => ErrorCode::InvalidInput,
                ConfigError::FileNeedsRepair(_) => ErrorCode::ConfigNeedsRepair,
                ConfigError::Read { .. } | ConfigError::Write { .. } => ErrorCode::Storage,
                ConfigError::Syntax(_) | ConfigError::Serialize(_) => ErrorCode::Internal,
            };
            IpcError::new(code, error)
        })?;
        self.apply(before).await;
        tracing::info!("settings saved");
        Ok(self.config_view())
    }

    async fn apply(&self, before: Config) {
        let after = self.config.current();
        if let Ok(logging) = &self.logging {
            logging.set_level(after.logging.level);
        }
        let collection = Arc::clone(&self.collection);
        if let Err(error) = blocking(move || collection.apply(&before, &after)).await {
            tracing::error!(error = %error.message, "could not apply the collection settings");
        }
    }

    pub(crate) fn collection(&self) -> &Collection {
        &self.collection
    }

    pub(crate) fn intelligence(&self) -> &Intelligence {
        &self.analysis.intelligence
    }

    pub(crate) fn extension_folder(&self) -> PathBuf {
        self.paths.root().join("extensions")
    }

    pub(crate) async fn rules(&self) -> RwLockReadGuard<'_, RuleBook> {
        self.rules.read().await
    }

    pub(crate) async fn reload_rules(&self) -> Result<(), StorageError> {
        self.reload_library().await.map(|_| ())
    }

    /// Reads extensions, rules and indicator lists again and uses them from now on.
    pub(crate) async fn reload_library(&self) -> Result<Vec<ExtensionInfo>, StorageError> {
        // Held throughout, so that two reloads cannot mix.
        let mut rules = self.rules.write().await;
        let (extensions, book) =
            load_library(&self.database, &self.extension_folder(), &self.analysis).await?;
        *rules = book;
        Ok(extensions)
    }

    /// Writes queued events and closes the database.
    pub async fn shutdown(self) -> Result<(), StorageError> {
        self.stop_traffic().await;
        self.retention.stop().await;
        self.presence.abort();
        // Collectors first, so that everything they delivered is written and evaluated.
        let collection = Arc::clone(&self.collection);
        if let Err(error) = blocking(move || collection.stop()).await {
            tracing::error!(error = %error.message, "could not stop the collectors");
        }
        let result = self.writer.shutdown().await;
        if self.pipeline.await.is_err() {
            tracing::error!("the evaluation of events ended unexpectedly");
        }
        if let Err(error) = &result {
            tracing::error!(%error, "shutdown was not clean");
        }
        self.database.close().await;
        tracing::info!("stopped");
        result
    }
}

/// Reads extensions, rules and indicator lists, and uses them from now on.
async fn load_library(
    database: &Database,
    extension_folder: &Path,
    analysis: &Analysis,
) -> Result<(Vec<ExtensionInfo>, RuleBook), StorageError> {
    let (extensions, provided) = extensions::load(database, extension_folder).await?;
    let rules = RuleBook::load(database, &provided.rules).await?;
    analysis
        .intelligence
        .load(database, &provided.indicators)
        .await?;
    analysis.set_rules(&rules);
    Ok((extensions, rules))
}

pub(crate) const PRESENCE_INTERVAL: Duration = Duration::from_secs(60);

/// Notes every minute which processes are running, so that one that ended while RustRaven
/// was closed can be recognised later.
async fn record_presence(database: Database) {
    loop {
        let snapshot = blocking(ProcessSnapshot::take).await;
        let result = match snapshot {
            Ok(Ok(snapshot)) => collection::record_running(&database, &snapshot).await,
            Ok(Err(error)) => Err(StorageError::Refused(error.to_string())),
            Err(error) => Err(StorageError::Refused(error.message)),
        };
        if let Err(error) = result {
            tracing::warn!(%error, "could not record running processes");
        }
        tokio::time::sleep(PRESENCE_INTERVAL).await;
    }
}

struct PlatformStatus {
    host: Result<HostInfo, PlatformError>,
    elevated: Result<bool, PlatformError>,
    capabilities: Vec<Capability>,
}

impl PlatformStatus {
    fn read() -> Self {
        Self {
            host: rustraven_platform::host_info(),
            elevated: rustraven_platform::is_elevated(),
            capabilities: rustraven_platform::capabilities(),
        }
    }
}

/// Runs work that waits for Windows or a disk away from the async threads.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, IpcError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| IpcError::new(ErrorCode::Internal, e))
}

pub(crate) async fn connections() -> Result<Vec<Connection>, IpcError> {
    blocking(rustraven_platform::connections)
        .await?
        .map_err(platform)
}

pub(crate) fn platform(error: PlatformError) -> IpcError {
    IpcError::new(ErrorCode::Platform, error)
}

fn error_text<T>(result: &Result<T, PlatformError>) -> Option<String> {
    result.as_ref().err().map(ToString::to_string)
}

pub(crate) fn storage(error: StorageError) -> IpcError {
    let code = match error {
        StorageError::WorkspaceExists(_)
        | StorageError::LastWorkspace
        | StorageError::Exists(_) => ErrorCode::Conflict,
        StorageError::WorkspaceMissing(_) | StorageError::Missing(_) => ErrorCode::NotFound,
        StorageError::WorkspaceName | StorageError::LayoutTooLarge | StorageError::Refused(_) => {
            ErrorCode::InvalidInput
        }
        _ => ErrorCode::Storage,
    };
    IpcError::new(code, error)
}
