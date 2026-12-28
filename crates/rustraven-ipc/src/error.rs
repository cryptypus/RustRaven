use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IpcError {
    pub code: ErrorCode,
    pub message: String,
}

impl IpcError {
    pub fn new(code: ErrorCode, message: impl ToString) -> Self {
        Self {
            code,
            message: message.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ErrorCode {
    /// The request was understood but its values are not allowed.
    InvalidInput,
    /// `config.toml` must be repaired before settings can be saved.
    ConfigNeedsRepair,
    /// The named item does not exist.
    NotFound,
    /// The change clashes with something that exists.
    Conflict,
    /// Reading or writing local data failed.
    Storage,
    /// Windows refused or failed to provide the information.
    Platform,
    /// RustRaven could not start, so no request can be answered.
    Startup,
    Internal,
}
