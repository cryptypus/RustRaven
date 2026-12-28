//! Collector interface, supervision and health.
//!
//! A [`Collector`] reads one source on its own thread. [`Telemetry`] starts and stops
//! collectors independently, restarts those that fail, and reports their health. One
//! failing collector never affects another.

mod supervisor;

use std::{
    sync::{Arc, Condvar, Mutex, PoisonError},
    time::Duration,
};

use rustraven_core::{EventKind, NewEvent, Timestamp};
use rustraven_storage::{EventSink, SubmitError};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use supervisor::Telemetry;

/// Reads one source of events.
pub trait Collector: Send + Sync + 'static {
    /// Stable identifier such as `eventlog`, used in the configuration and as
    /// [`EventSource::collector`](rustraven_core::EventSource).
    fn id(&self) -> &'static str;

    fn info(&self) -> CollectorInfo;

    /// Collects until [`Context::stopped`] or an error. Runs on its own thread and may
    /// block, but must return within a second after it is asked to stop.
    ///
    /// Call [`Context::ready`] once collection works. Until then the collector is shown
    /// as starting.
    fn run(&self, context: &Context) -> Result<(), CollectorError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CollectorInfo {
    /// Such as "Windows event log".
    pub name: String,
    /// One sentence on what is recorded.
    pub description: String,
    /// Rights needed beyond those of a standard user, if any.
    pub requirement: Option<String>,
    pub kinds: Vec<EventKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CollectorError {
    /// Trying again cannot help: rights or a Windows feature are missing, or there is
    /// nothing configured to collect.
    #[error("{0}")]
    Unavailable(String),
    /// Collection broke. It is started again after a delay.
    #[error("{0}")]
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum CollectorState {
    /// Switched off by the user, or not started yet.
    Stopped,
    Starting,
    Running,
    /// Cannot work with the current rights or configuration.
    Unavailable {
        reason: String,
    },
    /// Broke and will be started again.
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CollectorStatus {
    pub id: String,
    pub info: CollectorInfo,
    pub state: CollectorState,
    /// Since RustRaven started.
    #[ts(type = "number")]
    pub events: u64,
    /// Average over the last ten seconds.
    pub events_per_second: f32,
    pub last_event_at: Option<Timestamp>,
    /// Failures and unreadable records since RustRaven started.
    #[ts(type = "number")]
    pub errors: u64,
    pub last_error: Option<String>,
}

/// What a running collector works with.
pub struct Context {
    sink: EventSink,
    stop: StopSignal,
    health: Arc<supervisor::Health>,
    bookmarks: Arc<dyn Bookmarks>,
    collector: &'static str,
}

/// Where saved bookmarks are read from.
pub trait Bookmarks: Send + Sync {
    fn load(&self, key: &str) -> Option<String>;
}

impl Context {
    /// Whether the collector should return.
    pub fn stopped(&self) -> bool {
        self.stop.is_set()
    }

    /// Sleeps, but returns `true` at once when the collector should stop.
    pub fn wait(&self, duration: Duration) -> bool {
        self.stop.wait(duration)
    }

    /// A handle to pass to callbacks and other threads of the collector.
    pub fn stop_signal(&self) -> StopSignal {
        self.stop.clone()
    }

    pub fn ready(&self) {
        self.health.ready();
    }

    /// Stores an event, waiting for space in the queue. Prefer this when the source keeps
    /// its data, such as a log.
    pub fn deliver(&self, event: NewEvent) -> Result<(), CollectorError> {
        self.health.delivered();
        match self.sink.submit_blocking(event) {
            Ok(()) => Ok(()),
            Err(error) => Err(CollectorError::Failed(error.to_string())),
        }
    }

    /// Stores an event without waiting. For callbacks that must return quickly. If the
    /// queue is full, the loss is recorded.
    pub fn deliver_now(&self, event: NewEvent) {
        self.health.delivered();
        // Both failures are accounted for: a full queue records a gap, and a stopped
        // writer means RustRaven is closing.
        let (Ok(()) | Err(SubmitError::QueueFull | SubmitError::Stopped)) =
            self.sink.try_submit(event);
    }

    /// Records events that the source reports as lost.
    pub fn lost(&self, count: u64) {
        self.sink
            .record_loss(self.collector, Timestamp::now(), count);
    }

    /// Reports a problem that does not stop collection, such as an unreadable record.
    pub fn problem(&self, message: impl Into<String>) {
        self.health.problem(message.into());
    }

    /// Remembers how far the source was read, in order with delivered events.
    pub fn save_bookmark(&self, name: &str, value: &str) -> Result<(), CollectorError> {
        self.sink
            .bookmark_blocking(&format!("{}:{name}", self.collector), value)
            .map_err(|error| CollectorError::Failed(error.to_string()))
    }

    pub fn load_bookmark(&self, name: &str) -> Option<String> {
        let key = format!("{}:{name}", self.collector);
        self.sink
            .latest_bookmark(&key)
            .or_else(|| self.bookmarks.load(&key))
    }
}

/// Asks a collector to stop. Clones share the same signal.
#[derive(Clone, Default)]
pub struct StopSignal(Arc<(Mutex<bool>, Condvar)>);

impl StopSignal {
    pub fn set(&self) {
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.0.1.notify_all();
    }

    pub fn is_set(&self) -> bool {
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns `true` if the signal was set before the time ran out.
    pub fn wait(&self, duration: Duration) -> bool {
        let stopped = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (stopped, _) = self
            .0
            .1
            .wait_timeout_while(stopped, duration, |stopped| !*stopped)
            .unwrap_or_else(PoisonError::into_inner);
        *stopped
    }
}

/// Runs a collector without a database, for tests of collectors.
///
/// Returns what it delivered after `duration`, or as soon as `enough` returns `true`.
pub fn collect_for_test(
    collector: &dyn Collector,
    duration: Duration,
    enough: impl Fn(&[NewEvent]) -> bool,
) -> (Result<(), CollectorError>, Vec<NewEvent>) {
    supervisor::collect_for_test(collector, duration, enough)
}
