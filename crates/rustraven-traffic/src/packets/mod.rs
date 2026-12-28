//! Packets that Windows copies from a network interface.
//!
//! Encrypted content stays encrypted. What can be seen of it are the addresses, sizes,
//! times, and what both sides say before encryption starts, such as the server's name.

mod capture;
mod decode;
mod file;

pub(crate) use capture::file_time;
pub use capture::{
    CaptureInfo, Captures, FIELDS, FlowInfo, PacketDetail, PacketPage, PacketRow, PacketStatus,
};
pub use decode::{Field, Layer};
