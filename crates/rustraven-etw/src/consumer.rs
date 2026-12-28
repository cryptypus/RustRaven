//! Receives the events of a session.

use std::{
    collections::HashSet,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Mutex, PoisonError},
};

use rustraven_core::NewEvent;
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, INVALID_HANDLE_VALUE},
        System::Diagnostics::Etw::{
            CloseTrace, EVENT_HEADER_FLAG_32_BIT_HEADER, EVENT_RECORD, EVENT_TRACE_LOGFILEW,
            OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME,
            PROCESSTRACE_HANDLE, ProcessTrace,
        },
    },
    core::{HSTRING, PWSTR},
};

use crate::{
    decode::{Header, decode},
    providers::Provider,
    translate::Translator,
};

/// Where events and problems go.
pub(crate) trait Output: Sync {
    fn event(&self, event: NewEvent);
    fn problem(&self, message: String);
}

pub(crate) struct Receiver<'a> {
    output: &'a dyn Output,
    state: Mutex<State>,
}

struct State {
    translator: Translator,
    /// Problems already reported, so that a provider with an unknown event version does
    /// not report every event.
    reported: HashSet<String>,
}

impl<'a> Receiver<'a> {
    pub(crate) fn new(output: &'a dyn Output, translator: Translator) -> Self {
        let state = Mutex::new(State {
            translator,
            reported: HashSet::new(),
        });
        Self { output, state }
    }

    pub(crate) fn receive(&self, header: &Header, data: &[u8]) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match decode(header, data) {
            Ok(Some(decoded)) => {
                if let Some(event) = state.translator.event(header, decoded, data) {
                    self.output.event(event);
                }
            }
            Ok(None) => {}
            Err(error) => {
                let message = format!(
                    "could not read event {} of {}: {error}",
                    header.id,
                    header.provider.name()
                );
                if state.reported.insert(message.clone()) {
                    self.output.problem(message);
                }
            }
        }
    }
}

/// An open connection to a session. The receiver must outlive it, which the lifetime
/// ensures because Windows holds a pointer to it.
pub(crate) struct Consumer<'a> {
    handle: PROCESSTRACE_HANDLE,
    _receiver: &'a Receiver<'a>,
}

impl<'a> Consumer<'a> {
    pub(crate) fn open(session: &HSTRING, receiver: &'a Receiver<'a>) -> Result<Self, String> {
        let mut name: Vec<u16> = session.iter().copied().chain([0]).collect();
        let mut source = EVENT_TRACE_LOGFILEW {
            LoggerName: PWSTR(name.as_mut_ptr()),
            Context: std::ptr::from_ref(receiver).cast_mut().cast(),
            ..Default::default()
        };
        source.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        source.Anonymous2.EventRecordCallback = Some(received);
        // SAFETY: `source` and the name are valid during the call. The receiver, which
        // Windows passes to the callback, outlives the consumer.
        let handle = unsafe { OpenTraceW(&mut source) };
        if handle.Value == INVALID_HANDLE_VALUE.0 as u64 {
            let error = windows::core::Error::from_thread();
            return Err(format!("OpenTraceW failed: {}", error.message()));
        }
        Ok(Self {
            handle,
            _receiver: receiver,
        })
    }

    /// Delivers events until the session stops.
    pub(crate) fn run(&self) -> Result<(), String> {
        // SAFETY: the handle is open for as long as `self` exists.
        let code = unsafe { ProcessTrace(&[self.handle], None, None) };
        match code {
            ERROR_SUCCESS => Ok(()),
            other => Err(format!(
                "ProcessTrace failed: {}",
                other.to_hresult().message()
            )),
        }
    }
}

impl Drop for Consumer<'_> {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenTraceW and is closed once. The result only says
        // that the session has already ended.
        let _ = unsafe { CloseTrace(self.handle) };
    }
}

/// Called by Windows for each event, on the thread that runs [`Consumer::run`].
unsafe extern "system" fn received(record: *mut EVENT_RECORD) {
    // SAFETY: Windows passes a valid record that it does not change during the callback.
    let Some(record) = (unsafe { record.as_ref() }) else {
        return;
    };
    // SAFETY: this is the pointer given to OpenTraceW, and the receiver outlives the
    // consumer whose `run` is calling.
    let Some(receiver) = (unsafe { record.UserContext.cast::<Receiver>().as_ref() }) else {
        return;
    };
    let Some(provider) = Provider::from_guid(&record.EventHeader.ProviderId) else {
        return;
    };
    let data = if record.UserData.is_null() {
        &[]
    } else {
        // SAFETY: Windows states the length of the data together with the pointer, and
        // both stay valid during the callback.
        unsafe {
            std::slice::from_raw_parts(record.UserData.cast::<u8>(), record.UserDataLength.into())
        }
    };
    let short = u32::from(record.EventHeader.Flags) & EVENT_HEADER_FLAG_32_BIT_HEADER != 0;
    let header = Header {
        provider,
        id: record.EventHeader.EventDescriptor.Id,
        version: record.EventHeader.EventDescriptor.Version,
        pid: record.EventHeader.ProcessId,
        filetime: record.EventHeader.TimeStamp.max(0).cast_unsigned(),
        pointer_size: if short { 4 } else { 8 },
    };
    // A panic must not reach Windows' code, which would end the whole program.
    let result = catch_unwind(AssertUnwindSafe(|| receiver.receive(&header, data)));
    if result.is_err() {
        receiver.output.problem(format!(
            "event {} of {} could not be processed",
            header.id,
            provider.name()
        ));
    }
}
