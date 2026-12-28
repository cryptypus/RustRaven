use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use rustraven_core::{NewEvent, Timestamp};
use rustraven_storage::{Database, EventSink};

use crate::{
    Bookmarks, Collector, CollectorError, CollectorState, CollectorStatus, Context, StopSignal,
};

const FIRST_RESTART: Duration = Duration::from_secs(2);
const LONGEST_RESTART: Duration = Duration::from_secs(60);
/// After running this long, a failure counts as new and not as a repeated one.
const HEALTHY_AFTER: Duration = Duration::from_secs(60);
const RATE_SECONDS: u64 = 10;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct Health {
    state: Mutex<CollectorState>,
    events: AtomicU64,
    errors: AtomicU64,
    recent: Mutex<Recent>,
    last_error: Mutex<Option<String>>,
    started: Instant,
}

#[derive(Default)]
struct Recent {
    last_event_at: Option<Timestamp>,
    /// Events per second of the recent past, as (second, count).
    seconds: VecDeque<(u64, u64)>,
}

impl Health {
    fn new() -> Self {
        Self {
            state: Mutex::new(CollectorState::Stopped),
            events: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            recent: Mutex::default(),
            last_error: Mutex::default(),
            started: Instant::now(),
        }
    }

    pub(crate) fn ready(&self) {
        self.set(CollectorState::Running);
    }

    pub(crate) fn delivered(&self) {
        self.events.fetch_add(1, Ordering::Relaxed);
        let second = self.started.elapsed().as_secs();
        let mut recent = lock(&self.recent);
        recent.last_event_at = Some(Timestamp::now());
        match recent.seconds.back_mut() {
            Some((last, count)) if *last == second => *count += 1,
            _ => recent.seconds.push_back((second, 1)),
        }
        while recent
            .seconds
            .front()
            .is_some_and(|(s, _)| s + RATE_SECONDS < second)
        {
            recent.seconds.pop_front();
        }
    }

    pub(crate) fn problem(&self, message: String) {
        self.errors.fetch_add(1, Ordering::Relaxed);
        *lock(&self.last_error) = Some(message);
    }

    fn set(&self, state: CollectorState) {
        *lock(&self.state) = state;
    }

    fn rate(&self) -> f32 {
        let now = self.started.elapsed().as_secs();
        let recent = lock(&self.recent);
        let counted = recent
            .seconds
            .iter()
            .filter(|(second, _)| second + RATE_SECONDS >= now);
        counted.map(|(_, count)| *count as f32).sum::<f32>() / RATE_SECONDS as f32
    }
}

struct Entry {
    id: &'static str,
    collector: Mutex<Arc<dyn Collector>>,
    health: Arc<Health>,
    running: Mutex<Option<(StopSignal, JoinHandle<()>)>>,
}

struct DatabaseBookmarks {
    database: Database,
    runtime: tokio::runtime::Handle,
}

impl Bookmarks for DatabaseBookmarks {
    fn load(&self, key: &str) -> Option<String> {
        match self.runtime.block_on(self.database.bookmark(key)) {
            Ok(value) => value,
            Err(error) => {
                // The collector starts over; dedup keys keep records from being repeated.
                tracing::warn!(%error, key, "could not read a bookmark");
                None
            }
        }
    }
}

/// Starts, stops and watches collectors.
pub struct Telemetry {
    entries: Vec<Entry>,
    sink: EventSink,
    bookmarks: Arc<dyn Bookmarks>,
}

impl Telemetry {
    /// Must be called within a Tokio runtime.
    pub fn new(collectors: Vec<Arc<dyn Collector>>, sink: EventSink, database: Database) -> Self {
        let runtime = tokio::runtime::Handle::current();
        Self {
            entries: collectors
                .into_iter()
                .map(|collector| Entry {
                    id: collector.id(),
                    collector: Mutex::new(collector),
                    health: Arc::new(Health::new()),
                    running: Mutex::new(None),
                })
                .collect(),
            sink,
            bookmarks: Arc::new(DatabaseBookmarks { database, runtime }),
        }
    }

    /// Returns `false` if there is no such collector. Starting a running one is a no-op.
    pub fn start(&self, id: &str) -> bool {
        let Some(entry) = self.entry(id) else {
            return false;
        };
        let mut running = lock(&entry.running);
        if running
            .as_ref()
            .is_some_and(|(_, thread)| !thread.is_finished())
        {
            return true;
        }
        let stop = StopSignal::default();
        entry.health.set(CollectorState::Starting);
        let context = Context {
            sink: self.sink.clone(),
            stop: stop.clone(),
            health: Arc::clone(&entry.health),
            bookmarks: Arc::clone(&self.bookmarks),
            collector: entry.id,
        };
        let collector = Arc::clone(&lock(&entry.collector));
        let thread = thread::Builder::new()
            .name(format!("collect-{id}"))
            .spawn(move || supervise(&*collector, &context));
        match thread {
            Ok(thread) => *running = Some((stop, thread)),
            Err(error) => entry.health.set(CollectorState::Failed {
                reason: error.to_string(),
            }),
        }
        true
    }

    /// Exchanges a collector for one with other settings. If it was started, the new one
    /// starts. Blocks for up to a second.
    pub fn replace(&self, collector: Arc<dyn Collector>) {
        let id = collector.id();
        let Some(entry) = self.entry(id) else {
            return;
        };
        let started = lock(&entry.running).is_some();
        self.stop(id);
        *lock(&entry.collector) = collector;
        if started {
            self.start(id);
        }
    }

    /// Stops a collector and waits until it has returned. Blocks for up to a second.
    pub fn stop(&self, id: &str) -> bool {
        let Some(entry) = self.entry(id) else {
            return false;
        };
        if let Some((stop, thread)) = lock(&entry.running).take() {
            stop.set();
            // The thread catches panics itself, so joining cannot fail.
            let _ = thread.join();
        }
        entry.health.set(CollectorState::Stopped);
        true
    }

    /// Stops all collectors at the same time. Blocks for up to a second.
    pub fn stop_all(&self) {
        for entry in &self.entries {
            if let Some((stop, _)) = &*lock(&entry.running) {
                stop.set();
            }
        }
        for entry in &self.entries {
            self.stop(entry.id);
        }
    }

    pub fn status(&self) -> Vec<CollectorStatus> {
        self.entries
            .iter()
            .map(|entry| {
                let health = &entry.health;
                CollectorStatus {
                    id: entry.id.to_owned(),
                    info: lock(&entry.collector).info(),
                    state: lock(&health.state).clone(),
                    events: health.events.load(Ordering::Relaxed),
                    events_per_second: health.rate(),
                    last_event_at: lock(&health.recent).last_event_at,
                    errors: health.errors.load(Ordering::Relaxed),
                    last_error: lock(&health.last_error).clone(),
                }
            })
            .collect()
    }

    fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }
}

/// Runs a collector and starts it again when it breaks, waiting longer each time.
fn supervise(collector: &dyn Collector, context: &Context) {
    let mut delay = FIRST_RESTART;
    while !context.stopped() {
        context.health.set(CollectorState::Starting);
        let began = Instant::now();
        let result = run_once(collector, context);
        if context.stopped() {
            return;
        }
        let reason = match result {
            Err(CollectorError::Unavailable(reason)) => {
                tracing::info!(collector = collector.id(), %reason, "collector unavailable");
                context.health.set(CollectorState::Unavailable { reason });
                return;
            }
            Err(CollectorError::Failed(reason)) => reason,
            Ok(()) => "it ended unexpectedly".to_owned(),
        };
        tracing::warn!(collector = collector.id(), %reason, "collector failed");
        context.health.problem(reason.clone());
        context.health.set(CollectorState::Failed { reason });
        if began.elapsed() >= HEALTHY_AFTER {
            delay = FIRST_RESTART;
        }
        context.wait(delay);
        delay = (delay * 2).min(LONGEST_RESTART);
    }
}

fn run_once(collector: &dyn Collector, context: &Context) -> Result<(), CollectorError> {
    catch_unwind(AssertUnwindSafe(|| collector.run(context))).unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("unknown reason");
        Err(CollectorError::Failed(format!("crashed: {message}")))
    })
}

struct NoBookmarks;

impl Bookmarks for NoBookmarks {
    fn load(&self, _: &str) -> Option<String> {
        None
    }
}

pub(crate) fn collect_for_test(
    collector: &dyn Collector,
    duration: Duration,
    enough: impl Fn(&[NewEvent]) -> bool,
) -> (Result<(), CollectorError>, Vec<NewEvent>) {
    let (sink, mut events) = EventSink::detached(65_536);
    let stop = StopSignal::default();
    let context = Context {
        sink,
        stop: stop.clone(),
        health: Arc::new(Health::new()),
        bookmarks: Arc::new(NoBookmarks),
        collector: collector.id(),
    };
    let mut collected = Vec::new();
    let result = thread::scope(|scope| {
        let thread = scope.spawn(|| run_once(collector, &context));
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline && !thread.is_finished() {
            collected.extend(events.take());
            if enough(&collected) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        stop.set();
        thread.join().unwrap_or(Ok(()))
    });
    collected.extend(events.take());
    (result, collected)
}

#[cfg(test)]
mod tests {
    use rustraven_core::{EventKind, EventSource, Severity};
    use rustraven_storage::{EventWriter, WriterConfig};

    use super::*;
    use crate::CollectorInfo;

    type Behaviour = fn(&Context) -> Result<(), CollectorError>;

    struct Fake(&'static str, Behaviour);

    impl Collector for Fake {
        fn id(&self) -> &'static str {
            self.0
        }

        fn info(&self) -> CollectorInfo {
            CollectorInfo {
                name: self.0.to_owned(),
                description: String::new(),
                requirement: None,
                kinds: vec![EventKind::LogRecord],
            }
        }

        fn run(&self, context: &Context) -> Result<(), CollectorError> {
            (self.1)(context)
        }
    }

    fn event(n: u32) -> NewEvent {
        NewEvent {
            kind: EventKind::LogRecord,
            severity: Severity::Info,
            source: EventSource {
                collector: "steady".into(),
                provider: "test".into(),
                event_id: n,
            },
            occurred_at: Timestamp::now(),
            process: None,
            summary: String::new(),
            normalized: serde_json::json!({}),
            raw: None,
            dedup_key: Some(n.to_string()),
        }
    }

    /// Continues after the bookmark, like a log reader.
    fn steady(context: &Context) -> Result<(), CollectorError> {
        let mut next: u32 = context.load_bookmark("n").map_or(0, |n| n.parse().unwrap());
        context.ready();
        while !context.wait(Duration::from_millis(5)) {
            context.deliver(event(next))?;
            next += 1;
            context.save_bookmark("n", &next.to_string())?;
        }
        Ok(())
    }

    async fn until(condition: impl Fn() -> bool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !condition() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn collectors_fail_alone_and_resume_without_repeating() {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::open(folder.path().join("test.db")).await.unwrap();
        let config = WriterConfig {
            queue_capacity: 256,
            batch_size: 16,
        };
        let writer = EventWriter::start(database.clone(), config);
        let mut stored = writer.stored();
        let telemetry = Telemetry::new(
            vec![
                Arc::new(Fake("steady", steady)),
                Arc::new(Fake("crash", |_| panic!("on purpose"))),
                Arc::new(Fake("rights", |_| {
                    Err(CollectorError::Unavailable("needs administrator".into()))
                })),
            ],
            writer.sink(),
            database.clone(),
        );
        for id in ["steady", "crash", "rights"] {
            assert!(telemetry.start(id));
        }
        assert!(!telemetry.start("missing"));
        let state = |i: usize| telemetry.status()[i].state.clone();
        until(|| matches!(state(1), CollectorState::Failed { reason } if reason.contains("on purpose"))).await;
        until(|| matches!(state(2), CollectorState::Unavailable { .. })).await;
        until(|| state(0) == CollectorState::Running && telemetry.status()[0].events > 5).await;
        stored.changed().await.unwrap();
        assert!(!database.events_after(0, 10).await.unwrap().is_empty());

        tokio::task::block_in_place(|| telemetry.stop("steady"));
        assert_eq!(state(0), CollectorState::Stopped);
        telemetry.start("steady");
        until(|| state(0) == CollectorState::Running).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        tokio::task::block_in_place(|| telemetry.stop_all());
        let stats = writer.stats();
        writer.shutdown().await.unwrap();
        assert_eq!(stats.duplicates, 0, "the bookmark was ahead or behind");
        let stored = database.stats().await.unwrap().events;
        assert_eq!(stored as u64, telemetry.status()[0].events);
    }

    #[test]
    fn test_runs_return_what_was_delivered() {
        let (result, events) =
            collect_for_test(&Fake("steady", steady), Duration::from_secs(5), |e| {
                e.len() >= 3
            });
        assert_eq!(result, Ok(()));
        assert!(events.len() >= 3);
    }
}
