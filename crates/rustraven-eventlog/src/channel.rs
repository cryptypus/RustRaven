//! One channel of the event log and the position in it.

use std::time::{Duration, Instant};

use rustraven_core::{EventSource, NewEvent};
use rustraven_telemetry::{CollectorError, Context};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    ID, REQUIREMENT,
    api::{self, EventLogError, Handle, Signal, Start},
    interpret::{interpret, severity},
    messages::Messages,
    record::Record,
};

/// What is read of a channel that was never read before: the last day.
const RECENT: &str = "*[System[TimeCreated[timediff(@SystemTime) <= 86400000]]]";
const EVERYTHING: &str = "*";
/// A channel can appear later, for example when Sysmon is installed.
const RETRY: Duration = Duration::from_secs(60);

/// The last record that was read.
///
/// Record IDs start again from one when a log is cleared, so the time is needed to tell
/// whether the record with this ID is still the same one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Position {
    record_id: u64,
    time: String,
    /// The bookmark as Windows writes it.
    bookmark: String,
}

pub(crate) struct Channel {
    name: String,
    subscription: Option<Handle>,
    error: Option<EventLogError>,
    tried: Instant,
}

impl Channel {
    pub(crate) fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            subscription: None,
            error: None,
            tried: Instant::now(),
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.subscription.is_some()
    }

    /// Whether trying again cannot help without a change on the computer.
    pub(crate) fn is_refused(&self) -> bool {
        matches!(
            self.error,
            Some(EventLogError::Denied | EventLogError::Missing)
        )
    }

    pub(crate) fn reason(&self) -> Option<String> {
        self.error.as_ref().map(|error| match error {
            EventLogError::Denied => format!("{}: requires {REQUIREMENT}", self.name),
            other => format!("{}: {other}", self.name),
        })
    }

    pub(crate) fn should_retry(&self) -> bool {
        !self.is_open() && self.tried.elapsed() >= RETRY
    }

    pub(crate) fn open(&mut self, context: &Context, signal: &Signal) {
        self.tried = Instant::now();
        match self.subscribe(context, signal) {
            Ok(subscription) => {
                self.subscription = Some(subscription);
                self.error = None;
            }
            Err(error) => self.close(error, context),
        }
    }

    fn close(&mut self, error: EventLogError, context: &Context) {
        self.subscription = None;
        // The same reason is not reported at every attempt.
        if self.error.as_ref() != Some(&error) {
            self.error = Some(error);
            context.problem(self.reason().unwrap_or_default());
        }
    }

    fn subscribe(&self, context: &Context, signal: &Signal) -> Result<Handle, EventLogError> {
        let oldest = |query| api::subscribe(&self.name, query, Start::Oldest, signal);
        let Some(saved) = context.load_bookmark(&self.name) else {
            return oldest(RECENT);
        };
        let resumed = match serde_json::from_str::<Position>(&saved) {
            Ok(position) => resume(&self.name, &position, signal),
            Err(error) => {
                context.problem(format!("{}: invalid saved position: {error}", self.name));
                return oldest(RECENT);
            }
        };
        match resumed {
            Ok(Some(subscription)) => Ok(subscription),
            // The log was cleared, or so much was written that the record is gone. Either
            // way everything that is left is new.
            Ok(None) => {
                context.problem(format!(
                    "{}: the last record that was read is gone, so records may be missing",
                    self.name
                ));
                oldest(EVERYTHING)
            }
            Err(error) => Err(error),
        }
    }

    /// Stores the next records. Returns whether there may be more.
    pub(crate) fn read(
        &mut self,
        context: &Context,
        messages: &mut Messages,
    ) -> Result<bool, CollectorError> {
        let Some(subscription) = &self.subscription else {
            return Ok(false);
        };
        let events = match api::next(subscription) {
            Ok(events) => events,
            Err(error) => {
                self.close(error, context);
                return Ok(false);
            }
        };
        let mut last = None;
        for event in &events {
            match read_event(event, messages) {
                Ok((event_, record)) => {
                    context.deliver(event_)?;
                    last = Some((event, record));
                }
                Err(error) => context.problem(format!("{}: {error}", self.name)),
            }
        }
        if let Some((event, record)) = last {
            match save(event, record) {
                Ok(position) => context.save_bookmark(&self.name, &position)?,
                Err(error) => context.problem(format!("{}: {error}", self.name)),
            }
        }
        Ok(!events.is_empty())
    }
}

/// Continues after a position, or returns `None` if its record no longer exists.
fn resume(
    channel: &str,
    position: &Position,
    signal: &Signal,
) -> Result<Option<Handle>, EventLogError> {
    if !still_exists(channel, position)? {
        return Ok(None);
    }
    let Ok(bookmark) = api::bookmark(&position.bookmark) else {
        return Ok(None);
    };
    match api::subscribe(channel, EVERYTHING, Start::After(&bookmark), signal) {
        Ok(subscription) => Ok(Some(subscription)),
        // The record can disappear between the check and the subscription.
        Err(EventLogError::Failed { .. }) if !still_exists(channel, position)? => Ok(None),
        Err(error) => Err(error),
    }
}

fn still_exists(channel: &str, position: &Position) -> Result<bool, EventLogError> {
    let query = format!("*[System[EventRecordID={}]]", position.record_id);
    let results = api::query(channel, &query)?;
    for event in api::next(&results)? {
        let xml = api::event_xml(&event)?;
        if Record::parse(&xml).is_ok_and(|record| record.time_text == position.time) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn save(event: &Handle, record: Record) -> Result<String, String> {
    let position = Position {
        record_id: record.record_id,
        time: record.time_text,
        bookmark: api::bookmark_xml(event).map_err(|error| error.to_string())?,
    };
    serde_json::to_string(&position).map_err(|error| error.to_string())
}

fn read_event(event: &Handle, messages: &mut Messages) -> Result<(NewEvent, Record), String> {
    let xml = api::event_xml(event).map_err(|error| error.to_string())?;
    let record = Record::parse(&xml).map_err(|error| error.to_string())?;
    let summary = messages.summary(&record, event);
    Ok((new_event(&record, summary, xml), record))
}

fn new_event(record: &Record, summary: String, xml: String) -> NewEvent {
    let meaning = interpret(record);
    NewEvent {
        kind: meaning.kind,
        severity: severity(record.level),
        source: EventSource {
            collector: ID.to_owned(),
            provider: record.provider.clone(),
            event_id: record.event_id,
        },
        occurred_at: record.time,
        process: meaning.process,
        summary,
        normalized: Value::Object(meaning.fields),
        raw: Some(xml),
        dedup_key: Some(format!(
            "log:{}:{}:{}",
            record.channel, record.record_id, record.time_text
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::tests::xml;

    fn newest(channel: &str) -> (Handle, Record) {
        let results = api::query(channel, EVERYTHING).unwrap();
        let mut last = None;
        // The first batch is enough: any record that exists will do.
        for event in api::next(&results).unwrap() {
            let record = Record::parse(&api::event_xml(&event).unwrap()).unwrap();
            last = Some((event, record));
        }
        last.expect("the System log is never empty")
    }

    #[test]
    fn a_position_is_used_only_while_its_record_exists() {
        let (event, record) = newest("System");
        let position: Position = serde_json::from_str(&save(&event, record).unwrap()).unwrap();
        let signal = Signal::new().unwrap();
        let resumed = |position: &Position| resume("System", position, &signal).unwrap();

        let subscription = resumed(&position).unwrap();
        let next = api::next(&subscription).unwrap();
        let next = Record::parse(&api::event_xml(&next[0]).unwrap()).unwrap();
        assert!(next.record_id > position.record_id);

        // After a log was cleared, another record can have the same ID.
        let reused = Position {
            time: "2001-01-01T00:00:00.0000000Z".into(),
            ..position.clone()
        };
        assert!(resumed(&reused).is_none());
        let gone = Position {
            record_id: u64::from(u32::MAX) * 1000,
            ..position.clone()
        };
        assert!(resumed(&gone).is_none());
        let damaged = Position {
            bookmark: "<BookmarkList><Boo".into(),
            ..position
        };
        assert!(resumed(&damaged).is_none());
    }

    #[test]
    fn a_record_becomes_an_event() {
        let xml = xml("Test", 7, "<EventData><Data Name='A'>1</Data></EventData>");
        let record = Record::parse(&xml).unwrap();
        let event = new_event(&record, "Text".into(), xml.clone());
        assert_eq!(event.source.event_id, 7);
        assert_eq!(event.raw, Some(xml));
        assert_eq!(event.normalized["data.A"], "1");
        assert_eq!(
            event.dedup_key.as_deref(),
            Some("log:System:76399:2026-12-28T16:41:05.1234567Z")
        );
    }
}
