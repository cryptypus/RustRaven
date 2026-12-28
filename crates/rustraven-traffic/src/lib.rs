//! Two separate ways to look at network traffic.
//!
//! - [`http`]: a proxy on this computer. It sees only programs that the user pointed at
//!   it, and may show and change what they send and receive.
//! - [`packets`]: copies of the packets on a network interface. It can only watch.
//!
//! Neither starts by itself or changes a setting of Windows.

mod filter;
pub mod http;
pub mod packets;

pub use filter::{Filter, FilterError};

#[derive(Debug, thiserror::Error)]
pub enum TrafficError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0} no longer exists")]
    Missing(&'static str),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Platform(#[from] rustraven_platform::PlatformError),
    #[error("{0}")]
    Storage(#[from] rustraven_storage::StorageError),
    #[error("{0}")]
    Certificate(String),
}
