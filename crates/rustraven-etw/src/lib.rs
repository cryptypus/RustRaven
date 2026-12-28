//! Event Tracing for Windows collector.
//!
//! Reads process, image, DNS and TCP events as they happen, from a tracing session that
//! belongs to RustRaven alone. Sessions of other programs are never touched.

mod consumer;
mod decode;
mod delivery;
mod paths;
mod processes;
mod providers;
mod reader;
mod session;
mod translate;

use std::{sync::mpsc, thread, time::Duration};

use rustraven_core::EventKind;
use rustraven_telemetry::{Collector, CollectorError, CollectorInfo, Context};

use crate::{
    consumer::{Consumer, Receiver},
    delivery::{Delivery, Details, add_details},
    paths::Paths,
    processes::Processes,
    providers::Provider,
    session::{Losses, Session, SessionError},
    translate::Translator,
};

const ID: &str = "etw";
const REQUIREMENT: &str = "Administrator or Performance Log Users";
const WAITING_FOR_DETAILS: usize = 256;
const CHECK_LOSSES: Duration = Duration::from_secs(1);

/// Collects events from Event Tracing for Windows.
pub struct Etw {
    session: String,
    details: Option<Details>,
}

impl Etw {
    /// `name` identifies the tracing session. Two programs that collect at the same time
    /// need different ones.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            session: name.into(),
            details: None,
        }
    }

    /// Adds what the event itself does not say, such as the command line, to each process
    /// start before it is delivered. `details` runs on a thread of its own. When it cannot
    /// keep up, events are delivered without it.
    pub fn with_details(self, details: Details) -> Self {
        Self {
            details: Some(details),
            ..self
        }
    }
}

impl Collector for Etw {
    fn id(&self) -> &'static str {
        ID
    }

    fn info(&self) -> CollectorInfo {
        CollectorInfo {
            name: "Event Tracing for Windows".to_owned(),
            description: "Process starts and ends, loaded images outside the Windows folder, \
                          DNS lookups and TCP connections, as they happen."
                .to_owned(),
            requirement: Some(REQUIREMENT.to_owned()),
            kinds: vec![
                EventKind::ProcessCreated,
                EventKind::ProcessTerminated,
                EventKind::ImageLoaded,
                EventKind::DnsQuery,
                EventKind::NetworkConnection,
            ],
        }
    }

    fn run(&self, context: &Context) -> Result<(), CollectorError> {
        let failed = |message: String| CollectorError::Failed(message);
        let session = Session::start(&self.session).map_err(|error| match error {
            SessionError::Denied => CollectorError::Unavailable(format!("Requires {REQUIREMENT}")),
            SessionError::InUse(_) => CollectorError::Unavailable(error.to_string()),
            SessionError::Failed { .. } => failed(error.to_string()),
        })?;
        enable_providers(&session, context)?;

        thread::scope(|scope| {
            let (queue, waiting) = mpsc::sync_channel(WAITING_FOR_DETAILS);
            let worker = match self.details {
                Some(details) => {
                    thread::Builder::new()
                        .name("etw-details".to_owned())
                        .spawn_scoped(scope, move || add_details(&waiting, details, context))
                        .map_err(|error| failed(error.to_string()))?;
                    Some(queue)
                }
                None => None,
            };
            // The worker ends when this, which holds the queue, is dropped.
            let delivery = Delivery { context, worker };
            collect(session, &delivery, context)
        })
    }
}

/// Delivers events until the collector is stopped or the session ends.
fn collect(session: Session, delivery: &Delivery, context: &Context) -> Result<(), CollectorError> {
    // Read after the providers are on, so that no process can start unnoticed between.
    let processes = Processes::running().unwrap_or_else(|error| {
        context.problem(format!("running processes are not known: {error}"));
        Processes::default()
    });
    let translator = Translator {
        paths: Paths::new(),
        processes,
    };
    let receiver = Receiver::new(delivery, translator);
    let consumer = Consumer::open(&session.name, &receiver).map_err(CollectorError::Failed)?;
    let ended = thread::scope(|scope| {
        let reader = thread::Builder::new()
            .name("etw-events".to_owned())
            .spawn_scoped(scope, || consumer.run())
            .map_err(|error| error.to_string())?;
        context.ready();
        let mut seen = Losses::default();
        while !context.wait(CHECK_LOSSES) && !reader.is_finished() {
            report_losses(&session, &mut seen, context);
        }
        // Stopping the session hands over what is still buffered and ends the reader.
        drop(session);
        reader
            .join()
            .unwrap_or_else(|_| Err("reading events crashed".to_owned()))
    });
    if context.stopped() {
        return Ok(());
    }
    ended.map_err(CollectorError::Failed)?;
    let reason = "another program stopped the tracing session".to_owned();
    Err(CollectorError::Failed(reason))
}

/// Each provider has its own access rules, so one that is refused does not stop the others.
fn enable_providers(session: &Session, context: &Context) -> Result<(), CollectorError> {
    let mut refused = 0;
    let mut problems = Vec::new();
    for provider in Provider::ALL {
        if let Err(error) = session.enable(provider) {
            refused += usize::from(error == SessionError::Denied);
            problems.push(format!("{}: {error}", provider.name()));
        }
    }
    if problems.len() < Provider::ALL.len() {
        for problem in problems {
            context.problem(problem);
        }
        return Ok(());
    }
    Err(if refused == problems.len() {
        CollectorError::Unavailable(format!("Requires {REQUIREMENT}"))
    } else {
        CollectorError::Failed(problems.join("; "))
    })
}

fn report_losses(session: &Session, seen: &mut Losses, context: &Context) {
    let now = match session.losses() {
        Ok(now) => now,
        Err(error) => {
            context.problem(format!("lost events could not be counted: {error}"));
            return;
        }
    };
    let events = now.events.saturating_sub(seen.events);
    let buffers = now.buffers.saturating_sub(seen.buffers);
    *seen = now;
    // Windows does not say how many events a lost buffer held; it was at least one.
    context.lost(u64::from(events) + u64::from(buffers));
    if buffers > 0 {
        context.problem(format!(
            "Windows dropped {buffers} buffers with an unknown number of events"
        ));
    }
}

#[cfg(test)]
mod live_tests;
