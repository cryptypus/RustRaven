//! The one tracing session that RustRaven owns.

use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_SUCCESS,
            ERROR_WMI_INSTANCE_NOT_FOUND, GetLastError, HANDLE, WIN32_ERROR,
        },
        System::{
            Diagnostics::Etw::{
                CONTROLTRACE_HANDLE, ControlTraceW, ENABLE_TRACE_PARAMETERS,
                ENABLE_TRACE_PARAMETERS_VERSION_2, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                EVENT_FILTER_DESCRIPTOR, EVENT_FILTER_TYPE_EVENT_ID, EVENT_TRACE_CONTROL,
                EVENT_TRACE_CONTROL_QUERY, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_PROPERTIES,
                EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2, StartTraceW, WNODE_FLAG_TRACED_GUID,
            },
            Threading::CreateMutexW,
        },
    },
    core::HSTRING,
};

use crate::providers::Provider;

/// `TRACE_LEVEL_INFORMATION`, the level of every event that is read.
const LEVEL: u8 = 4;
const NAME_CAPACITY: usize = 256;
/// Clock used for time stamps: the performance counter, which ETW converts to `FILETIME`.
const QUERY_PERFORMANCE_COUNTER: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SessionError {
    #[error("access denied")]
    Denied,
    #[error("Another running RustRaven already uses the tracing session {0}")]
    InUse(String),
    #[error("{operation} failed: {message}")]
    Failed {
        operation: &'static str,
        message: String,
    },
}

fn failure(operation: &'static str, code: WIN32_ERROR) -> SessionError {
    match code {
        ERROR_ACCESS_DENIED => SessionError::Denied,
        other => SessionError::Failed {
            operation,
            message: other.to_hresult().message(),
        },
    }
}

fn check(operation: &'static str, code: WIN32_ERROR) -> Result<(), SessionError> {
    match code {
        ERROR_SUCCESS => Ok(()),
        other => Err(failure(operation, other)),
    }
}

/// `EVENT_TRACE_PROPERTIES` with the space for names that Windows writes behind it.
#[repr(C)]
struct Properties {
    header: EVENT_TRACE_PROPERTIES,
    session_name: [u16; NAME_CAPACITY],
    file_name: [u16; NAME_CAPACITY],
}

impl Properties {
    fn new() -> Self {
        let mut header = EVENT_TRACE_PROPERTIES {
            // In kilobytes. Sized so that a burst of process starts fits between flushes.
            BufferSize: 64,
            MinimumBuffers: 16,
            MaximumBuffers: 64,
            LogFileMode: EVENT_TRACE_REAL_TIME_MODE,
            // In seconds; the shortest that Windows accepts.
            FlushTimer: 1,
            LoggerNameOffset: std::mem::offset_of!(Self, session_name) as u32,
            LogFileNameOffset: std::mem::offset_of!(Self, file_name) as u32,
            ..Default::default()
        };
        header.Wnode.BufferSize = size_of::<Self>() as u32;
        header.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        header.Wnode.ClientContext = QUERY_PERFORMANCE_COUNTER;
        Self {
            header,
            session_name: [0; NAME_CAPACITY],
            file_name: [0; NAME_CAPACITY],
        }
    }
}

/// Exists for as long as a process uses the session, so that a session left behind by a
/// crash can be told from one that another RustRaven is reading.
struct Claim(HANDLE);

impl Claim {
    fn new(session: &str) -> Result<Self, SessionError> {
        let name = HSTRING::from(format!("Global\\{session}-tracing-session"));
        // SAFETY: `name` outlives the call, and no security attributes are passed.
        let result = unsafe { CreateMutexW(None, false, &name) };
        // SAFETY: only reads the calling thread's last error, which the call above set.
        let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        match result {
            Ok(handle) => {
                let claim = Self(handle);
                if existed {
                    return Err(SessionError::InUse(session.to_owned()));
                }
                Ok(claim)
            }
            // It exists and belongs to another user.
            Err(error) if error.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                Err(SessionError::InUse(session.to_owned()))
            }
            Err(error) => Err(SessionError::Failed {
                operation: "CreateMutexW",
                message: error.message(),
            }),
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateMutexW and is closed once. Closing a valid
        // handle cannot fail in a way that could be handled here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Events that Windows could not deliver, since the session started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Losses {
    pub(crate) events: u32,
    /// Buffers of unknown content that were dropped.
    pub(crate) buffers: u32,
}

/// A running real-time session. Stopped when dropped.
pub(crate) struct Session {
    handle: CONTROLTRACE_HANDLE,
    pub(crate) name: HSTRING,
    _claim: Claim,
}

impl Session {
    /// Starts a session, replacing one of the same name that a crash left behind.
    pub(crate) fn start(name: &str) -> Result<Self, SessionError> {
        let claim = Claim::new(name)?;
        let name = HSTRING::from(name);
        let mut started = Self::try_start(&name);
        if let Err(ERROR_ALREADY_EXISTS) = started {
            tracing::info!(session = ?name, "stopping a tracing session left by a crash");
            stop(CONTROLTRACE_HANDLE::default(), &name)?;
            started = Self::try_start(&name);
        }
        match started {
            Ok(handle) => Ok(Self {
                handle,
                name,
                _claim: claim,
            }),
            Err(code) => Err(failure("StartTraceW", code)),
        }
    }

    fn try_start(name: &HSTRING) -> Result<CONTROLTRACE_HANDLE, WIN32_ERROR> {
        let mut properties = Properties::new();
        let mut handle = CONTROLTRACE_HANDLE::default();
        // SAFETY: `properties` starts with the expected structure, states its whole size
        // and has room for both names. `handle` is writable and `name` outlives the call.
        let code = unsafe { StartTraceW(&mut handle, name, (&raw mut properties).cast()) };
        match code {
            ERROR_SUCCESS => Ok(handle),
            other => Err(other),
        }
    }

    pub(crate) fn enable(&self, provider: Provider) -> Result<(), SessionError> {
        let filter = event_id_filter(provider.events());
        let mut descriptor = EVENT_FILTER_DESCRIPTOR {
            Ptr: filter.as_ptr() as u64,
            Size: size_of_val(filter.as_slice()) as u32,
            Type: EVENT_FILTER_TYPE_EVENT_ID,
        };
        let parameters = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableFilterDesc: &mut descriptor,
            FilterDescCount: 1,
            ..Default::default()
        };
        // SAFETY: the parameters point to `descriptor` and that to `filter`, both of which
        // outlive the call. Windows copies the filter.
        let code = unsafe {
            EnableTraceEx2(
                self.handle,
                &provider.guid(),
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                LEVEL,
                provider.keywords(),
                0,
                0,
                Some(&parameters),
            )
        };
        check("EnableTraceEx2", code)
    }

    pub(crate) fn losses(&self) -> Result<Losses, SessionError> {
        let properties = control(self.handle, &self.name, EVENT_TRACE_CONTROL_QUERY)?;
        Ok(Losses {
            events: properties.header.EventsLost,
            buffers: properties.header.RealTimeBuffersLost,
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Err(error) = stop(self.handle, &self.name) {
            tracing::error!(session = ?self.name, %error, "could not stop the tracing session");
        }
    }
}

/// `EVENT_FILTER_EVENT_ID`: "include", a reserved byte, the count, and the identifiers.
fn event_id_filter(ids: &[u16]) -> Vec<u16> {
    let include = u16::from_ne_bytes([1, 0]);
    let mut filter = vec![include, ids.len() as u16];
    filter.extend_from_slice(ids);
    filter
}

fn control(
    handle: CONTROLTRACE_HANDLE,
    name: &HSTRING,
    code: EVENT_TRACE_CONTROL,
) -> Result<Properties, SessionError> {
    let mut properties = Properties::new();
    // SAFETY: as in `try_start`. A null handle means the session is found by its name.
    let result = unsafe { ControlTraceW(handle, name, (&raw mut properties).cast(), code) };
    check("ControlTraceW", result).map(|()| properties)
}

fn stop(handle: CONTROLTRACE_HANDLE, name: &HSTRING) -> Result<(), SessionError> {
    match control(handle, name, EVENT_TRACE_CONTROL_STOP) {
        Ok(_) => Ok(()),
        // Somebody else, such as `logman`, already stopped it.
        Err(SessionError::Failed { message, .. })
            if message == ERROR_WMI_INSTANCE_NOT_FOUND.to_hresult().message() =>
        {
            Ok(())
        }
        Err(error) => Err(error),
    }
}
