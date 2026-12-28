use std::{
    collections::HashMap,
    mem,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use rustraven_core::{NewEvent, StorageConfig, Timestamp};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::{Notify, mpsc, oneshot, watch},
    task::JoinHandle,
    time::sleep,
};
use ts_rs::TS;

use crate::{Database, StorageError, events};

const FIRST_RETRY: Duration = Duration::from_millis(100);
const LONGEST_RETRY: Duration = Duration::from_secs(5);
/// Attempts per batch once shutdown has started, so a broken disk cannot hang exit.
const SHUTDOWN_ATTEMPTS: u32 = 3;

#[derive(Debug)]
enum Item {
    Event(Box<NewEvent>),
    Bookmark { key: String, value: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriterConfig {
    pub queue_capacity: usize,
    pub batch_size: usize,
}

impl From<&StorageConfig> for WriterConfig {
    fn from(config: &StorageConfig) -> Self {
        Self {
            queue_capacity: config.write_queue_capacity as usize,
            batch_size: config.write_batch_size as usize,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WriterStats {
    pub queue_capacity: u32,
    pub queued: u32,
    /// Since startup.
    #[ts(type = "number")]
    pub written: u64,
    /// Events skipped since startup because they were already stored.
    #[ts(type = "number")]
    pub duplicates: u64,
    /// Events lost since startup because the queue was full.
    #[ts(type = "number")]
    pub lost: u64,
    /// Set while writing is failing and being retried.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SubmitError {
    #[error("the event queue is full; the loss was recorded")]
    QueueFull,
    #[error("the event writer has stopped")]
    Stopped,
}

#[derive(Debug, Clone, Copy)]
struct Gap {
    first: Timestamp,
    last: Timestamp,
    lost: u64,
}

#[derive(Debug, Default)]
struct Shared {
    written: AtomicU64,
    duplicates: AtomicU64,
    lost: AtomicU64,
    error: Mutex<Option<String>>,
    gaps: Mutex<HashMap<String, Gap>>,
    gap_added: Notify,
    /// The latest bookmarks, which may still be waiting in the queue.
    bookmarks: Mutex<HashMap<String, String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every critical section here is a single assignment or map operation, so the
    // data is valid even if a holder panicked.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Handle that collectors use to hand over events.
#[derive(Debug, Clone)]
pub struct EventSink {
    queue: mpsc::Sender<Item>,
    shared: Arc<Shared>,
}

/// What was delivered to a sink without a database. For tests of collectors.
#[derive(Debug)]
pub struct Detached(mpsc::Receiver<Item>);

impl Detached {
    /// Events delivered since the last call.
    pub fn take(&mut self) -> Vec<NewEvent> {
        let mut events = Vec::new();
        while let Ok(item) = self.0.try_recv() {
            if let Item::Event(event) = item {
                events.push(*event);
            }
        }
        events
    }
}

impl EventSink {
    /// A sink that keeps events in memory for a test to look at.
    pub fn detached(capacity: usize) -> (Self, Detached) {
        let (queue, receiver) = mpsc::channel(capacity);
        let shared = Arc::default();
        (Self { queue, shared }, Detached(receiver))
    }

    /// Waits for space in the queue. For collectors that can pause their source.
    pub async fn submit(&self, event: NewEvent) -> Result<(), SubmitError> {
        self.queue
            .send(Item::Event(Box::new(event)))
            .await
            .map_err(|_| SubmitError::Stopped)
    }

    /// Like [`Self::submit`], for collectors that run on their own thread. Must not be
    /// called from an async task.
    pub fn submit_blocking(&self, event: NewEvent) -> Result<(), SubmitError> {
        self.queue
            .blocking_send(Item::Event(Box::new(event)))
            .map_err(|_| SubmitError::Stopped)
    }

    /// Remembers how far a collector has read. It is stored in order with the events, so
    /// it can never be ahead of them. Read it back with `Database::bookmark`.
    pub fn bookmark_blocking(&self, key: &str, value: &str) -> Result<(), SubmitError> {
        lock(&self.shared.bookmarks).insert(key.to_owned(), value.to_owned());
        self.queue
            .blocking_send(Item::Bookmark {
                key: key.to_owned(),
                value: value.to_owned(),
            })
            .map_err(|_| SubmitError::Stopped)
    }

    /// A bookmark set since startup. The database may not have it yet.
    pub fn latest_bookmark(&self, key: &str) -> Option<String> {
        lock(&self.shared.bookmarks).get(key).cloned()
    }

    /// Never waits. For callbacks that must return immediately. If the queue is full
    /// the event is lost, and the loss is written to the database as a gap.
    pub fn try_submit(&self, event: NewEvent) -> Result<(), SubmitError> {
        match self.queue.try_send(Item::Event(Box::new(event))) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Closed(_)) => Err(SubmitError::Stopped),
            Err(mpsc::error::TrySendError::Full(item)) => {
                if let Item::Event(event) = item {
                    self.record_loss(&event.source.collector, event.occurred_at, 1);
                }
                Err(SubmitError::QueueFull)
            }
        }
    }

    /// Records events that the source itself reports as lost, such as an ETW session
    /// whose buffers overflowed.
    pub fn record_loss(&self, collector: &str, at: Timestamp, lost: u64) {
        if lost == 0 {
            return;
        }
        self.shared.lost.fetch_add(lost, Ordering::Relaxed);
        lock(&self.shared.gaps)
            .entry(collector.to_owned())
            .and_modify(|gap| {
                gap.first = gap.first.min(at);
                gap.last = gap.last.max(at);
                gap.lost += lost;
            })
            .or_insert(Gap {
                first: at,
                last: at,
                lost,
            });
        self.shared.gap_added.notify_one();
    }

    pub fn stats(&self) -> WriterStats {
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let capacity = self.queue.max_capacity();
        WriterStats {
            queue_capacity: count(capacity),
            queued: count(capacity - self.queue.capacity()),
            written: self.shared.written.load(Ordering::Relaxed),
            duplicates: self.shared.duplicates.load(Ordering::Relaxed),
            lost: self.shared.lost.load(Ordering::Relaxed),
            error: lock(&self.shared.error).clone(),
        }
    }
}

/// Owns the task that moves events from the queue to the database.
#[derive(Debug)]
pub struct EventWriter {
    sink: EventSink,
    stop: oneshot::Sender<()>,
    task: JoinHandle<Result<(), StorageError>>,
    stored: watch::Sender<i64>,
}

impl EventWriter {
    pub fn start(database: Database, config: WriterConfig) -> Self {
        let (queue, receiver) = mpsc::channel(config.queue_capacity);
        let (stop, stopped) = oneshot::channel();
        let shared = Arc::new(Shared::default());
        let (stored, _) = watch::channel(0);
        let task = WriterTask {
            stored: stored.clone(),
            database,
            receiver,
            shared: Arc::clone(&shared),
            batch_size: config.batch_size,
            stopping: false,
        };
        Self {
            sink: EventSink { queue, shared },
            stop,
            task: tokio::spawn(task.run(stopped)),
            stored,
        }
    }

    /// Tells when events were stored. The value is the id of the latest one, or 0 before
    /// the first. Read them with `Database::events_after`. The sender is dropped when the
    /// writer stops.
    pub fn stored(&self) -> watch::Receiver<i64> {
        self.stored.subscribe()
    }

    pub fn sink(&self) -> EventSink {
        self.sink.clone()
    }

    pub fn stats(&self) -> WriterStats {
        self.sink.stats()
    }

    /// Stops accepting events, writes everything already queued, and reports anything
    /// that could not be written.
    pub async fn shutdown(self) -> Result<(), StorageError> {
        // Without this copy, subscribers learn that the writer stopped when the task ends.
        drop(self.stored);
        // An error means the task already ended; its result is read below.
        let _ = self.stop.send(());
        match self.task.await {
            Ok(result) => result,
            Err(join) => Err(StorageError::UnwrittenEvents {
                lost: self.sink.stats().queued as usize,
                reason: join.to_string(),
            }),
        }
    }
}

struct WriterTask {
    database: Database,
    receiver: mpsc::Receiver<Item>,
    stored: watch::Sender<i64>,
    shared: Arc<Shared>,
    batch_size: usize,
    stopping: bool,
}

impl WriterTask {
    async fn run(mut self, mut stopped: oneshot::Receiver<()>) -> Result<(), StorageError> {
        let mut batch = Vec::with_capacity(self.batch_size);
        loop {
            tokio::select! {
                _ = &mut stopped, if !self.stopping => {
                    self.stopping = true;
                    // Queued events can still be received; new ones are refused.
                    self.receiver.close();
                    continue;
                }
                received = self.receiver.recv_many(&mut batch, self.batch_size) => {
                    if received == 0 {
                        return self.write(&mut batch, &mut stopped).await;
                    }
                }
                () = self.shared.gap_added.notified() => {}
            }
            self.write(&mut batch, &mut stopped).await?;
        }
    }

    /// Writes the batch and any recorded gaps, retrying until it succeeds. Gives up
    /// only during shutdown.
    async fn write(
        &mut self,
        batch: &mut Vec<Item>,
        stopped: &mut oneshot::Receiver<()>,
    ) -> Result<(), StorageError> {
        let gaps = mem::take(&mut *lock(&self.shared.gaps));
        if batch.is_empty() && gaps.is_empty() {
            return Ok(());
        }
        let mut delay = FIRST_RETRY;
        let mut attempts_while_stopping = 0;
        loop {
            let error = match self.try_write(batch, &gaps).await {
                Ok(stored) => {
                    let events = batch.iter().filter(|i| matches!(i, Item::Event(_))).count();
                    let duplicates = (events - stored.len()) as u64;
                    let inserted = stored.len() as u64;
                    if let Some(latest) = stored.last() {
                        self.stored.send_replace(*latest);
                    }
                    self.shared.written.fetch_add(inserted, Ordering::Relaxed);
                    self.shared
                        .duplicates
                        .fetch_add(duplicates, Ordering::Relaxed);
                    if lock(&self.shared.error).take().is_some() {
                        tracing::info!("event writing recovered");
                    }
                    batch.clear();
                    return Ok(());
                }
                Err(error) => error,
            };
            let reason = error.to_string();
            tracing::error!(%error, events = batch.len(), "could not write events, retrying");
            *lock(&self.shared.error) = Some(reason.clone());

            if self.stopping {
                attempts_while_stopping += 1;
                if attempts_while_stopping >= SHUTDOWN_ATTEMPTS {
                    let lost = batch.len() + self.receiver.len();
                    return Err(StorageError::UnwrittenEvents { lost, reason });
                }
                sleep(FIRST_RETRY).await;
                continue;
            }
            tokio::select! {
                _ = &mut *stopped => {
                    self.stopping = true;
                    self.receiver.close();
                }
                () = sleep(delay) => delay = (delay * 2).min(LONGEST_RETRY),
            }
        }
    }

    async fn try_write(
        &self,
        batch: &[Item],
        gaps: &HashMap<String, Gap>,
    ) -> Result<Vec<i64>, sqlx::Error> {
        let mut transaction = self.database.begin_write().await?;
        let recorded_at = Timestamp::now();
        let mut stored = Vec::with_capacity(batch.len());
        for item in batch {
            match item {
                Item::Event(event) => {
                    stored.extend(events::insert(&mut transaction, event, recorded_at).await?);
                }
                Item::Bookmark { key, value } => {
                    sqlx::query(
                        "INSERT INTO bookmarks (key, value) VALUES (?, ?) \
                         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                    )
                    .bind(key)
                    .bind(value)
                    .execute(&mut *transaction)
                    .await?;
                }
            }
        }
        for (collector, gap) in gaps {
            sqlx::query(
                "INSERT INTO collection_gaps (collector, started_at, ended_at, lost_events) \
                 VALUES (?, ?, ?, ?)",
            )
            .bind(collector)
            .bind(gap.first.as_micros())
            .bind(gap.last.as_micros())
            .bind(gap.lost.cast_signed())
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(stored)
    }
}
