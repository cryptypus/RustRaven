//! Application lifecycle and request handling, shared by every front end.

mod collection;
mod console;
mod exports;
mod extensions;
mod graph;
mod handle;
mod intelligence;
mod investigations;
pub mod live_log;
mod log_buffer;
mod logging;
mod pipeline;
mod retention;
mod rules;
mod runtime;
mod search;
mod traffic;

pub use logging::{Logging, LoggingError};
pub use runtime::{Runtime, StartError, use_proxy_guard};

pub use rustraven_core::{ConfigStore, DataPaths};
pub use rustraven_platform::wait_for_previous_instance;
pub use rustraven_traffic::http::run_proxy_guard;
