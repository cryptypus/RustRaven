use windows::Win32::Foundation::ERROR_ACCESS_DENIED;

use crate::Detail;

/// Why Windows did not give a value.
pub(crate) enum Refusal {
    AccessDenied,
    Other(String),
}

impl From<windows::core::Error> for Refusal {
    fn from(error: windows::core::Error) -> Self {
        if error.code() == ERROR_ACCESS_DENIED.to_hresult() {
            Self::AccessDenied
        } else {
            Self::Other(error.message())
        }
    }
}

impl<T> From<Result<T, Refusal>> for Detail<T> {
    fn from(result: Result<T, Refusal>) -> Self {
        match result {
            Ok(value) => Self::Known { value },
            Err(Refusal::AccessDenied) => Self::AccessDenied,
            Err(Refusal::Other(reason)) => Self::Unknown { reason },
        }
    }
}
