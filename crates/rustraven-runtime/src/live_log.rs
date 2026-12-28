//! A live view of everything RustRaven does, in the console window of debug builds. Only
//! method names are shown for requests, never their contents.

use std::{
    collections::HashMap,
    io::Write,
    sync::{
        OnceLock,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use rustraven_core::LogLevel;
use rustraven_ipc::{IpcError, Request};

/// Lines waiting to be printed. Selecting text in a console pauses its output, and then
/// further lines are left out so that RustRaven itself never waits.
const WAITING: usize = 1_000;
/// The same request is shown at most this often, with the number of times it ran.
const REPEAT: Duration = Duration::from_secs(20);
const SLOW: Duration = Duration::from_millis(500);
const LONGEST_TEXT: usize = 300;

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const GREY: &str = "\x1b[90m";
const RED: &str = "\x1b[91m";
const GREEN: &str = "\x1b[92m";
const YELLOW: &str = "\x1b[93m";
const BLUE: &str = "\x1b[94m";
const CYAN: &str = "\x1b[96m";

enum Line {
    Action(String),
    Request {
        method: String,
        took: Duration,
        error: Option<String>,
    },
    Log {
        level: LogLevel,
        component: String,
        message: String,
    },
}

static LINES: OnceLock<Option<SyncSender<Line>>> = OnceLock::new();

/// Opens the live view. Does nothing in release builds, which have no console.
pub fn start() {
    LINES.get_or_init(|| {
        let title = "RustRaven live log";
        if !cfg!(debug_assertions) || !rustraven_platform::prepare_console(title) {
            return None;
        }
        println!(
            "\n  {BOLD}{GREEN}RustRaven{RESET} {}  {GREY}live log{RESET}\n",
            env!("CARGO_PKG_VERSION")
        );
        println!(
            "  {GREEN}you{RESET} {GREY}what you do{RESET}   {CYAN}call{RESET} {GREY}work and its \
             time{RESET}   {BLUE}info{RESET} {YELLOW}warn{RESET} {RED}error{RESET} {GREY}messages{RESET}\n"
        );
        let (sender, receiver) = sync_channel(WAITING);
        thread::Builder::new()
            .name("live-log".to_owned())
            .spawn(move || print_all(&receiver))
            .ok()?;
        Some(sender)
    });
}

fn send(line: impl FnOnce() -> Line) {
    if let Some(Some(lines)) = LINES.get() {
        // A full queue means that the console is paused.
        let _ = lines.try_send(line());
    }
}

/// Something the user did in the window.
pub(crate) fn action(text: &str) {
    send(|| Line::Action(text.to_owned()));
}

pub(crate) fn log(level: LogLevel, component: &str, message: &str) {
    send(|| Line::Log {
        level,
        component: component.to_owned(),
        message: message.to_owned(),
    });
}

/// Measures one request from the window.
pub struct RequestTimer(Option<(String, Instant)>);

impl RequestTimer {
    pub fn start(request: &Request) -> Self {
        let watched = matches!(LINES.get(), Some(Some(_)));
        // Actions get a line of their own.
        if !watched || matches!(request, Request::AppAction(_)) {
            return Self(None);
        }
        let method = serde_json::to_value(request)
            .ok()
            .and_then(|value| Some(value.get("method")?.as_str()?.to_owned()));
        Self(method.map(|method| (method, Instant::now())))
    }

    pub fn finish(self, error: Option<&IpcError>) {
        if let Some((method, started)) = self.0 {
            send(|| Line::Request {
                method,
                took: started.elapsed(),
                error: error.map(|error| error.message.clone()),
            });
        }
    }
}

fn print_all(lines: &Receiver<Line>) {
    let mut repeats = Repeats::default();
    while let Ok(line) = lines.recv() {
        if let Some(text) = format(&line, &mut repeats) {
            // Without a console there is nobody to tell.
            let _ = writeln!(
                std::io::stdout(),
                "  {GREY}{}{RESET}  {text}",
                rustraven_platform::local_time()
            );
        }
    }
}

/// When each request was last shown, and how often it ran unseen since.
#[derive(Default)]
struct Repeats(HashMap<String, (Instant, u32)>);

impl Repeats {
    /// How often the request ran since it was last shown, or `None` to stay quiet.
    fn count(&mut self, method: &str, notable: bool) -> Option<u32> {
        let now = Instant::now();
        match self.0.get_mut(method) {
            Some((shown, unseen)) if !notable && now.duration_since(*shown) < REPEAT => {
                *unseen += 1;
                None
            }
            Some(entry) => Some(std::mem::replace(entry, (now, 0)).1 + 1),
            None => {
                self.0.insert(method.to_owned(), (now, 0));
                Some(1)
            }
        }
    }
}

fn format(line: &Line, repeats: &mut Repeats) -> Option<String> {
    match line {
        Line::Action(text) => Some(format!(
            "{GREEN}{BOLD}you  {RESET}  {BOLD}{}{RESET}",
            clean(text)
        )),
        Line::Request {
            method,
            took,
            error,
        } => {
            let slow = *took >= SLOW;
            let times = repeats.count(method, slow || error.is_some())?;
            let color = if slow { YELLOW } else { GREY };
            let mut text = format!(
                "{CYAN}call {RESET}  {method:<26}{color}{:>7} ms{RESET}",
                took.as_millis()
            );
            if times > 1 {
                text.push_str(&format!("  {GREY}{times} times{RESET}"));
            }
            if let Some(error) = error {
                text.push_str(&format!("  {RED}{}{RESET}", clean(error)));
            }
            Some(text)
        }
        Line::Log {
            level,
            component,
            message,
        } => {
            let color = match level {
                LogLevel::Error => RED,
                LogLevel::Warn => YELLOW,
                LogLevel::Info => BLUE,
                LogLevel::Debug | LogLevel::Trace => GREY,
            };
            Some(format!(
                "{color}{:<5}{RESET}  {GREY}{component:<12}{RESET} {}",
                level.as_str(),
                clean(message)
            ))
        }
    }
}

/// One line without control characters, which could otherwise change the console.
fn clean(text: &str) -> String {
    let mut clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(LONGEST_TEXT)
        .collect();
    if text.chars().nth(LONGEST_TEXT).is_some() {
        clean.push('…');
    }
    clean
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(took: u64, error: Option<&str>) -> Line {
        Line::Request {
            method: "process.list".to_owned(),
            took: Duration::from_millis(took),
            error: error.map(str::to_owned),
        }
    }

    #[test]
    fn repeated_requests_are_folded_until_one_is_slow_or_fails() {
        let mut repeats = Repeats::default();
        assert!(format(&call(5, None), &mut repeats).is_some());
        assert!(format(&call(5, None), &mut repeats).is_none());
        assert!(format(&call(5, None), &mut repeats).is_none());
        let slow = format(&call(900, None), &mut repeats).unwrap();
        assert!(slow.contains("3 times") && slow.contains(YELLOW), "{slow}");
        let failed = format(&call(5, Some("no access")), &mut repeats).unwrap();
        assert!(
            failed.contains("no access") && !failed.contains("times"),
            "{failed}"
        );
    }

    #[test]
    fn text_from_outside_cannot_control_the_console() {
        assert_eq!(clean("a\x1b[2Jb\nc"), "a [2Jb c");
        assert_eq!(clean(&"x".repeat(400)).chars().count(), LONGEST_TEXT + 1);
    }
}
