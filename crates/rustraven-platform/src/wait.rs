//! Waiting for Windows to signal that something happened.

use std::time::Duration;

use windows::Win32::{
    Foundation::{HANDLE, WAIT_FAILED, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, WaitForMultipleObjects},
};

use crate::{
    PlatformError,
    windows_impl::{OwnedHandle, failed},
};

/// The most handles Windows can wait for at once.
pub(crate) const MAX_HANDLES: usize = 64;

/// An event object. A manual one stays signalled until the next operation resets it; an
/// automatic one is reset by a successful wait.
pub(crate) fn event(manual: bool) -> Result<OwnedHandle, PlatformError> {
    // SAFETY: no pointers are passed: the event has no name and default security.
    let event =
        unsafe { CreateEventW(None, manual, false, None) }.map_err(failed("CreateEventW"))?;
    Ok(OwnedHandle(event))
}

/// Index of the first signalled handle, or `None` when the time ran out.
///
/// `handles` must be open, and there must be between 1 and [`MAX_HANDLES`] of them.
pub(crate) fn any(handles: &[HANDLE], timeout: Duration) -> Result<Option<usize>, PlatformError> {
    let timeout = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: the slice is valid for the call. A closed handle would only make it fail.
    let result = unsafe { WaitForMultipleObjects(handles, false, timeout) };
    if result == WAIT_FAILED {
        return Err(failed("WaitForMultipleObjects")(
            windows::core::Error::from_thread(),
        ));
    }
    let index = result.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
    Ok((index < handles.len()).then_some(index))
}
