//! Windows event log collector.
//!
//! Follows channels of the event log. The position in each channel is saved with the
//! records, so reading continues where it ended.

mod api;
mod channel;
mod interpret;
mod messages;
mod record;

use std::time::{Duration, Instant};

use rustraven_core::EventKind;
use rustraven_telemetry::{Collector, CollectorError, CollectorInfo, Context};

pub use api::{EventLogError, channels};

use crate::{api::Signal, channel::Channel, messages::Messages};

const ID: &str = "eventlog";
const REQUIREMENT: &str = "Administrator or Event Log Readers";
/// How long to wait before looking whether the collector should stop.
const WAIT_MILLISECONDS: u32 = 250;
/// Channels are also read without a signal, in case Windows did not send one.
const READ_ANYWAY: Duration = Duration::from_secs(5);

/// Collects records from channels of the Windows event log.
pub struct EventLog {
    channels: Vec<String>,
}

impl EventLog {
    pub fn new(channels: Vec<String>) -> Self {
        let mut unique: Vec<String> = Vec::new();
        for channel in channels {
            if !unique
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&channel))
            {
                unique.push(channel);
            }
        }
        Self { channels: unique }
    }
}

impl Collector for EventLog {
    fn id(&self) -> &'static str {
        ID
    }

    fn info(&self) -> CollectorInfo {
        CollectorInfo {
            name: "Windows event log".to_owned(),
            description: format!("Records from {}.", self.channels.join(", ")),
            requirement: self
                .channels
                .iter()
                .any(|name| name.eq_ignore_ascii_case("Security"))
                .then(|| format!("{REQUIREMENT} for the Security channel")),
            kinds: vec![
                EventKind::LogRecord,
                EventKind::ProcessCreated,
                EventKind::ProcessTerminated,
                EventKind::ServiceChanged,
                EventKind::ImageLoaded,
                EventKind::FileChanged,
                EventKind::NetworkConnection,
                EventKind::DnsQuery,
                EventKind::RegistryChanged,
            ],
        }
    }

    fn run(&self, context: &Context) -> Result<(), CollectorError> {
        if self.channels.is_empty() {
            let reason = "No event log channels are selected".to_owned();
            return Err(CollectorError::Unavailable(reason));
        }
        let failed = |error: EventLogError| CollectorError::Failed(error.to_string());
        let signal = Signal::new().map_err(failed)?;
        let mut channels: Vec<Channel> = self.channels.iter().map(|n| Channel::new(n)).collect();
        for channel in &mut channels {
            channel.open(context, &signal);
        }
        if !channels.iter().any(Channel::is_open) {
            return Err(nothing_to_read(&channels));
        }
        context.ready();

        let mut messages = Messages::default();
        let mut last_read = Instant::now();
        let mut more = true;
        while !context.stopped() {
            if !more && !signal.wait(WAIT_MILLISECONDS) && last_read.elapsed() < READ_ANYWAY {
                continue;
            }
            signal.reset().map_err(failed)?;
            last_read = Instant::now();
            more = false;
            for channel in &mut channels {
                if channel.should_retry() {
                    channel.open(context, &signal);
                }
                // One batch at a time, so that a long history in one channel does not
                // delay live records in another.
                more |= channel.read(context, &mut messages)?;
            }
            if !channels.iter().any(Channel::is_open) {
                return Err(nothing_to_read(&channels));
            }
        }
        Ok(())
    }
}

fn nothing_to_read(channels: &[Channel]) -> CollectorError {
    let reasons: Vec<String> = channels.iter().filter_map(Channel::reason).collect();
    let reasons = reasons.join("; ");
    // Anything else, such as a stopped event log service, can pass.
    if channels.iter().all(Channel::is_refused) {
        CollectorError::Unavailable(format!("No channel can be read: {reasons}"))
    } else {
        CollectorError::Failed(reasons)
    }
}

#[cfg(test)]
mod live_tests;
