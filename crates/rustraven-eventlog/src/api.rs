//! Safe wrappers for the parts of the Windows Event Log API that are used.

use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ACCESS_DENIED, ERROR_EVT_CHANNEL_NOT_FOUND,
            ERROR_EVT_MAX_INSERTS_REACHED, ERROR_EVT_UNRESOLVED_PARAMETER_INSERT,
            ERROR_EVT_UNRESOLVED_VALUE_INSERT, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_OPERATION,
            ERROR_NO_MORE_ITEMS, ERROR_TIMEOUT, HANDLE, WAIT_OBJECT_0, WIN32_ERROR,
        },
        System::{
            EventLog::{
                EVT_HANDLE, EvtClose, EvtCreateBookmark, EvtFormatMessage, EvtFormatMessageEvent,
                EvtNext, EvtNextChannelPath, EvtOpenChannelEnum, EvtOpenPublisherMetadata,
                EvtQuery, EvtQueryChannelPath, EvtRender, EvtRenderBookmark, EvtRenderEventXml,
                EvtSubscribe, EvtSubscribeStartAfterBookmark, EvtSubscribeStartAtOldestRecord,
                EvtSubscribeStrict, EvtUpdateBookmark,
            },
            Threading::{CreateEventW, ResetEvent, WaitForSingleObject},
        },
    },
    core::{Error, HSTRING, PCWSTR},
};

/// Records fetched at once.
const BATCH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EventLogError {
    #[error("access denied")]
    Denied,
    #[error("there is no such channel")]
    Missing,
    #[error("{operation} failed: {message}")]
    Failed {
        operation: &'static str,
        message: String,
    },
}

fn failed(operation: &'static str) -> impl Fn(Error) -> EventLogError {
    move |error| match WIN32_ERROR::from_error(&error) {
        Some(ERROR_ACCESS_DENIED) => EventLogError::Denied,
        Some(ERROR_EVT_CHANNEL_NOT_FOUND) => EventLogError::Missing,
        _ => EventLogError::Failed {
            operation,
            message: error.message(),
        },
    }
}

fn is(error: &Error, codes: &[WIN32_ERROR]) -> bool {
    WIN32_ERROR::from_error(error).is_some_and(|code| codes.contains(&code))
}

/// Any object of the Event Log API.
pub(crate) struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful call of the API and is closed once.
        // Closing a valid handle cannot fail in a way that could be handled here.
        let _ = unsafe { EvtClose(self.0) };
    }
}

/// Set by Windows when a subscription has new records.
pub(crate) struct Signal(HANDLE);

impl Signal {
    pub(crate) fn new() -> Result<Self, EventLogError> {
        // SAFETY: an unnamed event without security attributes needs no memory.
        unsafe { CreateEventW(None, true, true, PCWSTR::null()) }
            .map(Self)
            .map_err(failed("CreateEventW"))
    }

    pub(crate) fn wait(&self, milliseconds: u32) -> bool {
        // SAFETY: the handle is open for as long as `self` exists.
        unsafe { WaitForSingleObject(self.0, milliseconds) == WAIT_OBJECT_0 }
    }

    /// Must be called before reading, so that records which arrive meanwhile set it again.
    pub(crate) fn reset(&self) -> Result<(), EventLogError> {
        // SAFETY: as in `wait`.
        unsafe { ResetEvent(self.0) }.map_err(failed("ResetEvent"))
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateEventW and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) enum Start<'a> {
    /// The oldest record that matches the query.
    Oldest,
    /// The record after the bookmark. Fails if the bookmarked record is gone.
    After(&'a Handle),
}

/// Follows a channel. `signal` must stay open for as long as the subscription is used.
pub(crate) fn subscribe(
    channel: &str,
    query: &str,
    start: Start,
    signal: &Signal,
) -> Result<Handle, EventLogError> {
    let (bookmark, flags) = match start {
        Start::Oldest => (None, EvtSubscribeStartAtOldestRecord.0),
        Start::After(bookmark) => (
            Some(bookmark.0),
            EvtSubscribeStartAfterBookmark.0 | EvtSubscribeStrict.0,
        ),
    };
    // SAFETY: both strings outlive the call, the handles are open, and without a callback
    // there is no code that Windows could call later.
    unsafe {
        EvtSubscribe(
            None,
            Some(signal.0),
            &HSTRING::from(channel),
            &HSTRING::from(query),
            bookmark,
            None,
            None,
            flags,
        )
    }
    .map(Handle)
    .map_err(failed("EvtSubscribe"))
}

pub(crate) fn query(channel: &str, query: &str) -> Result<Handle, EventLogError> {
    // SAFETY: both strings outlive the call; no session means this computer.
    unsafe {
        EvtQuery(
            None,
            &HSTRING::from(channel),
            &HSTRING::from(query),
            EvtQueryChannelPath.0,
        )
    }
    .map(Handle)
    .map_err(failed("EvtQuery"))
}

/// The next records, or none if all that exist were read. Does not wait for new ones.
pub(crate) fn next(results: &Handle) -> Result<Vec<Handle>, EventLogError> {
    let mut events = [0isize; BATCH];
    let mut returned = 0;
    // SAFETY: the array is writable and its length goes with it.
    match unsafe { EvtNext(results.0, &mut events, 0, 0, &mut returned) } {
        // Only the first `returned` entries are handles.
        Ok(()) => Ok(events
            .iter()
            .take(returned as usize)
            .map(|event| Handle(EVT_HANDLE(*event)))
            .collect()),
        // A subscription reports an invalid operation when nothing is left to read.
        Err(error)
            if is(
                &error,
                &[ERROR_NO_MORE_ITEMS, ERROR_TIMEOUT, ERROR_INVALID_OPERATION],
            ) =>
        {
            Ok(Vec::new())
        }
        Err(error) => Err(failed("EvtNext")(error)),
    }
}

fn render(object: &Handle, flags: u32) -> Result<String, EventLogError> {
    let mut buffer = vec![0u16; 4096];
    loop {
        let bytes = size_of_val(buffer.as_slice()) as u32;
        let (mut used, mut properties) = (0, 0);
        // SAFETY: the buffer is writable for `bytes` bytes.
        let result = unsafe {
            EvtRender(
                None,
                object.0,
                flags,
                bytes,
                Some(buffer.as_mut_ptr().cast()),
                &mut used,
                &mut properties,
            )
        };
        match result {
            Ok(()) => return Ok(text(&buffer, used as usize / 2)),
            Err(error) if is(&error, &[ERROR_INSUFFICIENT_BUFFER]) && used > bytes => {
                buffer.resize((used as usize).div_ceil(2), 0);
            }
            Err(error) => return Err(failed("EvtRender")(error)),
        }
    }
}

/// Text up to the terminator, and never past what was written.
fn text(buffer: &[u16], used: usize) -> String {
    let written = &buffer[..used.min(buffer.len())];
    let end = written.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&written[..end.unwrap_or(written.len())])
}

pub(crate) fn event_xml(event: &Handle) -> Result<String, EventLogError> {
    render(event, EvtRenderEventXml.0)
}

/// A bookmark at the given record.
pub(crate) fn bookmark_xml(event: &Handle) -> Result<String, EventLogError> {
    // SAFETY: a null text creates an empty bookmark.
    let bookmark = unsafe { EvtCreateBookmark(PCWSTR::null()) }
        .map(Handle)
        .map_err(failed("EvtCreateBookmark"))?;
    // SAFETY: both handles are open.
    unsafe { EvtUpdateBookmark(bookmark.0, event.0) }.map_err(failed("EvtUpdateBookmark"))?;
    render(&bookmark, EvtRenderBookmark.0)
}

pub(crate) fn bookmark(xml: &str) -> Result<Handle, EventLogError> {
    // SAFETY: the text outlives the call.
    unsafe { EvtCreateBookmark(&HSTRING::from(xml)) }
        .map(Handle)
        .map_err(failed("EvtCreateBookmark"))
}

/// Opens the descriptions of a provider's events, or `None` if it has none here.
pub(crate) fn publisher(name: &str) -> Option<Handle> {
    // SAFETY: the name outlives the call. Failure is normal: programs are uninstalled
    // while their records stay in the log.
    unsafe { EvtOpenPublisherMetadata(None, &HSTRING::from(name), PCWSTR::null(), 0, 0) }
        .ok()
        .map(Handle)
}

/// The message that Event Viewer shows, or `None` if the provider has none for this event.
pub(crate) fn message(publisher: &Handle, event: &Handle) -> Option<String> {
    let mut buffer = vec![0u16; 1024];
    loop {
        let mut used = 0;
        // SAFETY: both handles are open, and the buffer goes with its length.
        let result = unsafe {
            EvtFormatMessage(
                Some(publisher.0),
                Some(event.0),
                0,
                None,
                EvtFormatMessageEvent.0,
                Some(&mut buffer),
                &mut used,
            )
        };
        // With these errors Windows still writes the text and leaves placeholders in it.
        const INCOMPLETE: &[WIN32_ERROR] = &[
            ERROR_EVT_UNRESOLVED_VALUE_INSERT,
            ERROR_EVT_UNRESOLVED_PARAMETER_INSERT,
            ERROR_EVT_MAX_INSERTS_REACHED,
        ];
        match result {
            Ok(()) => return Some(text(&buffer, used as usize)),
            Err(error) if is(&error, INCOMPLETE) => return Some(text(&buffer, used as usize)),
            Err(error)
                if is(&error, &[ERROR_INSUFFICIENT_BUFFER]) && used as usize > buffer.len() =>
            {
                buffer.resize(used as usize, 0);
            }
            Err(_) => return None,
        }
    }
}

/// Names of all channels on this computer, sorted. Not all of them can be read by everyone.
pub fn channels() -> Result<Vec<String>, EventLogError> {
    // SAFETY: no session means this computer.
    let list = unsafe { EvtOpenChannelEnum(None, 0) }
        .map(Handle)
        .map_err(failed("EvtOpenChannelEnum"))?;
    let mut names = Vec::new();
    let mut buffer = vec![0u16; 256];
    loop {
        let mut used = 0;
        // SAFETY: the buffer goes with its length.
        match unsafe { EvtNextChannelPath(list.0, Some(&mut buffer), &mut used) } {
            Ok(()) => names.push(text(&buffer, used as usize)),
            Err(error)
                if is(&error, &[ERROR_INSUFFICIENT_BUFFER]) && used as usize > buffer.len() =>
            {
                buffer.resize(used as usize, 0);
            }
            Err(error) if is(&error, &[ERROR_NO_MORE_ITEMS]) => break,
            Err(error) => return Err(failed("EvtNextChannelPath")(error)),
        }
    }
    names.sort_by_key(|name| name.to_lowercase());
    Ok(names)
}
