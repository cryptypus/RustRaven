use std::{
    io,
    path::{Path, PathBuf},
};

use rustraven_core::LogLevel;
use rustraven_ipc::LogLine;
use tracing_appender::{
    non_blocking::WorkerGuard,
    rolling::{RollingFileAppender, Rotation},
};
use tracing_subscriber::{
    EnvFilter, Registry, layer::SubscriberExt, reload, util::SubscriberInitExt,
};

use crate::log_buffer::LogBuffer;

const KEPT_LOG_FILES: usize = 14;

#[derive(Debug, thiserror::Error)]
pub enum LoggingError {
    #[error("could not create the log folder {path}: {source}")]
    CreateFolder { path: PathBuf, source: io::Error },
    #[error("could not open a log file: {0}")]
    OpenFile(#[from] tracing_appender::rolling::InitError),
    #[error("logging was already set up: {0}")]
    AlreadySet(#[from] tracing_subscriber::util::TryInitError),
}

/// Writes JSON log lines to daily files. Dropping this flushes what is buffered.
pub struct Logging {
    filter: reload::Handle<EnvFilter, Registry>,
    recent: LogBuffer,
    _flush_on_drop: WorkerGuard,
}

impl Logging {
    /// Sets up logging for the whole process. Can succeed only once.
    pub fn start(folder: &Path, level: LogLevel) -> Result<Self, LoggingError> {
        std::fs::create_dir_all(folder).map_err(|source| LoggingError::CreateFolder {
            path: folder.to_owned(),
            source,
        })?;
        let file = RollingFileAppender::builder()
            .rotation(Rotation::DAILY)
            .filename_prefix("rustraven")
            .filename_suffix("log")
            .max_log_files(KEPT_LOG_FILES)
            .build(folder)?;
        let (writer, guard) = tracing_appender::non_blocking(file);
        let (filter, handle) = reload::Layer::new(filter_for(level));
        let recent = LogBuffer::default();
        let lines = tracing_subscriber::fmt::layer().json().with_writer(writer);
        tracing_subscriber::registry()
            .with(filter)
            .with(lines)
            .with(recent.clone())
            .try_init()?;
        log_panics();
        Ok(Self {
            filter: handle,
            recent,
            _flush_on_drop: guard,
        })
    }

    /// Lines written after `sequence`, limited to those still kept in memory.
    pub(crate) fn lines_after(&self, sequence: u64) -> Vec<LogLine> {
        self.recent.after(sequence)
    }

    pub(crate) fn set_level(&self, level: LogLevel) {
        if let Err(error) = self.filter.reload(filter_for(level)) {
            tracing::error!(%error, "could not change the log level");
        }
    }
}

/// Notes a crash in the local log, which is the only place it is reported to.
fn log_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info.payload_as_str().unwrap_or("no message");
        let location = info.location().map(ToString::to_string);
        tracing::error!(message, location, "RustRaven crashed in one of its threads");
        previous(info);
    }));
}

/// The chosen level applies to RustRaven; libraries only log warnings and errors.
fn filter_for(level: LogLevel) -> EnvFilter {
    EnvFilter::new(format!("warn,rustraven={}", level.as_str()))
}
