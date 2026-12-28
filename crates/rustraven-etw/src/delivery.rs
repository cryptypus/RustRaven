//! Hands events over, adding details to process starts on the way.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::mpsc,
};

use rustraven_core::{EventKind, NewEvent, ProcessKey};
use rustraven_telemetry::Context;
use serde_json::{Map, Value};

use crate::consumer::Output;

/// Adds fields to the process start of the given process.
pub(crate) type Details = fn(ProcessKey, &mut Map<String, Value>);

pub(crate) struct Delivery<'a> {
    pub(crate) context: &'a Context,
    /// Takes process starts that need details.
    pub(crate) worker: Option<mpsc::SyncSender<NewEvent>>,
}

impl Output for Delivery<'_> {
    fn event(&self, event: NewEvent) {
        let event = match &self.worker {
            Some(worker) if event.kind == EventKind::ProcessCreated => {
                match worker.try_send(event) {
                    Ok(()) => return,
                    Err(
                        mpsc::TrySendError::Full(event) | mpsc::TrySendError::Disconnected(event),
                    ) => event,
                }
            }
            _ => event,
        };
        self.context.deliver_now(event);
    }

    fn problem(&self, message: String) {
        self.context.problem(message);
    }
}

/// Runs until the sending side is dropped.
pub(crate) fn add_details(waiting: &mpsc::Receiver<NewEvent>, details: Details, context: &Context) {
    for mut event in waiting {
        // When stopping there is no time left for details, but the events are kept.
        if !context.stopped()
            && let Some(message) = add(&mut event, details)
        {
            context.problem(message);
        }
        context.deliver_now(event);
    }
}

/// Returns a problem if `details` crashed.
fn add(event: &mut NewEvent, details: Details) -> Option<String> {
    let (Some(process), Value::Object(fields)) = (event.process, &mut event.normalized) else {
        return None;
    };
    catch_unwind(AssertUnwindSafe(|| details(process, fields)))
        .err()
        .map(|_| format!("details of process {} could not be read", process.pid))
}
