use std::{
    collections::VecDeque,
    fmt::{self, Write},
    sync::{Arc, Mutex, PoisonError},
};

use rustraven_core::{LogLevel, Timestamp};
use rustraven_ipc::LogLine;
use tracing::{
    Event, Level, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{Layer, layer::Context};

use crate::live_log;

const CAPACITY: usize = 2_000;

/// The most recent log lines, for the Output panel. The log files hold everything.
#[derive(Clone, Default)]
pub(crate) struct LogBuffer(Arc<Mutex<Lines>>);

#[derive(Default)]
struct Lines {
    last_sequence: u64,
    lines: VecDeque<LogLine>,
}

impl LogBuffer {
    pub(crate) fn after(&self, sequence: u64) -> Vec<LogLine> {
        let state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let start = state
            .lines
            .partition_point(|line| line.sequence <= sequence);
        state.lines.range(start..).cloned().collect()
    }

    fn push(&self, level: LogLevel, component: String, message: String) {
        live_log::log(level, &component, &message);
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.last_sequence += 1;
        let sequence = state.last_sequence;
        if state.lines.len() == CAPACITY {
            state.lines.pop_front();
        }
        state.lines.push_back(LogLine {
            sequence,
            at: Timestamp::now(),
            level,
            component,
            message,
        });
    }
}

impl<S: Subscriber> Layer<S> for LogBuffer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut text = Text::default();
        event.record(&mut text);
        let metadata = event.metadata();
        let root = metadata.target().split("::").next().unwrap_or_default();
        let component = root.trim_start_matches("rustraven_").to_owned();
        self.push(
            level(metadata.level()),
            component,
            text.message + &text.fields,
        );
    }
}

fn level(level: &Level) -> LogLevel {
    match *level {
        Level::ERROR => LogLevel::Error,
        Level::WARN => LogLevel::Warn,
        Level::INFO => LogLevel::Info,
        Level::DEBUG => LogLevel::Debug,
        Level::TRACE => LogLevel::Trace,
    }
}

/// Collects the message and then `name=value` for every other field.
#[derive(Default)]
struct Text {
    message: String,
    fields: String,
}

impl Visit for Text {
    /// Without the quotation marks that debug formatting adds.
    fn record_str(&mut self, field: &Field, value: &str) {
        self.record_debug(field, &format_args!("{value}"));
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        // Writing to a String cannot fail.
        let _ = if field.name() == "message" {
            write!(self.message, "{value:?}")
        } else {
            write!(self.fields, " {}={value:?}", field.name())
        };
    }
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::layer::SubscriberExt;

    use super::*;

    #[test]
    fn lines_keep_their_level_component_and_fields() {
        let buffer = LogBuffer::default();
        let subscriber = tracing_subscriber::registry().with(buffer.clone());
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(target: "rustraven_storage::writer", events = 3, file = "a.db", "retrying");
        });
        let [line] = &buffer.after(0)[..] else {
            panic!("expected one line")
        };
        assert_eq!(line.level, LogLevel::Warn);
        assert_eq!(line.component, "storage");
        assert_eq!(line.message, "retrying events=3 file=a.db");
    }

    #[test]
    fn old_lines_are_dropped_and_reading_continues_from_a_sequence() {
        let buffer = LogBuffer::default();
        for n in 0..CAPACITY + 5 {
            buffer.push(LogLevel::Info, String::new(), n.to_string());
        }
        let all = buffer.after(0);
        assert_eq!(all.len(), CAPACITY);
        assert_eq!(all[0].sequence, 6);
        let last = all[CAPACITY - 1].sequence;
        assert_eq!(buffer.after(last - 2).len(), 2);
        assert!(buffer.after(last).is_empty());
    }
}
