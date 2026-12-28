//! Live packets from Packet Monitor, the capture driver that is part of Windows.
//!
//! Microsoft documents the interface but ships no header for it and says to load the
//! library at run time: <https://learn.microsoft.com/windows/win32/pktmon/pktmon-reference>.
//! It only observes. Packets are copied, never held back or changed.

use std::{
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr, slice,
};

use windows::{
    Win32::{
        Foundation::{E_ACCESSDENIED, FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::{HRESULT, HSTRING, PCWSTR, s, w},
};

use crate::PlatformError;

const API_VERSION: u32 = 0x0001_0000;
const NETWORK_INTERFACES: i32 = 1;
/// Of 256 KB each, the largest allowed. Gives slow moments time to pass.
const BUFFERS: u16 = 10;
/// Longest part of a packet that is kept, the largest allowed.
const LONGEST: u16 = 9_000;
const NAME: usize = 64;
const DESCRIPTION: usize = 128;

type Handle = *mut c_void;

#[repr(C)]
struct SourceSpecification {
    kind: i32,
    name: [u16; NAME],
    description: [u16; DESCRIPTION],
    id: u32,
    secondary_id: u32,
    parent_id: u32,
    present: u32,
    detail: [u64; 2],
}

#[repr(C)]
struct StreamConfiguration {
    context: *mut c_void,
    on_event: Option<unsafe extern "system" fn(*mut c_void, *const c_void, i32)>,
    on_data: Option<unsafe extern "system" fn(*mut c_void, *const Descriptor)>,
    buffer_multiplier: u16,
    truncation: u16,
}

#[repr(C)]
struct Descriptor {
    data: *const u8,
    data_size: u32,
    metadata_offset: u32,
    packet_offset: u32,
    packet_length: u32,
    missed_write: u32,
    missed_read: u32,
}

/// Without gaps between the fields, unlike the documentation suggests.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Metadata {
    group: u64,
    count: u16,
    appearance: u16,
    direction: u16,
    packet_type: u16,
    component: u16,
    edge: u16,
    reserved: u16,
    drop_reason: u32,
    drop_location: u32,
    processor: u16,
    timestamp: i64,
}

macro_rules! api {
    ($($field:ident: $name:literal fn($($argument:ty),*) $(-> $result:ty)?;)*) => {
        struct Api {
            library: HMODULE,
            $($field: unsafe extern "system" fn($($argument),*) $(-> $result)?,)*
        }

        impl Api {
            fn load() -> Result<Self, PlatformError> {
                // SAFETY: the name is a constant, and only System32 is searched.
                let library = unsafe {
                    LoadLibraryExW(w!("pktmonapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
                }
                .map_err(|_| failed("Packet capture", "this Windows has no Packet Monitor"))?;
                $(
                    // SAFETY: `library` is loaded and the name is a constant.
                    let $field = unsafe { GetProcAddress(library, s!($name)) }.ok_or_else(|| {
                        failed("Packet capture", concat!("Windows does not offer ", $name))
                    })?;
                    // SAFETY: the signature is the documented one of this function.
                    let $field = unsafe {
                        std::mem::transmute::<
                            unsafe extern "system" fn() -> isize,
                            unsafe extern "system" fn($($argument),*) $(-> $result)?,
                        >($field)
                    };
                )*
                Ok(Self { library, $($field,)* })
            }
        }
    };
}

api! {
    initialize: "PacketMonitorInitialize" fn(u32, *mut c_void, *mut Handle) -> HRESULT;
    uninitialize: "PacketMonitorUninitialize" fn(Handle);
    sources: "PacketMonitorEnumDataSources"
        fn(Handle, i32, u8, usize, *mut usize, *mut u8) -> HRESULT;
    create_session: "PacketMonitorCreateLiveSession" fn(Handle, PCWSTR, *mut Handle) -> HRESULT;
    close_session: "PacketMonitorCloseSessionHandle" fn(Handle);
    add_source: "PacketMonitorAddSingleDataSourceToSession"
        fn(Handle, *const SourceSpecification) -> HRESULT;
    create_stream: "PacketMonitorCreateRealtimeStream"
        fn(Handle, *const StreamConfiguration, *mut Handle) -> HRESULT;
    close_stream: "PacketMonitorCloseRealtimeStream" fn(Handle);
    attach: "PacketMonitorAttachOutputToSession" fn(Handle, Handle) -> HRESULT;
    set_active: "PacketMonitorSetSessionActive" fn(Handle, u8) -> HRESULT;
}

fn failed(operation: &'static str, message: impl ToString) -> PlatformError {
    PlatformError {
        operation,
        message: message.to_string(),
    }
}

fn check(operation: &'static str, result: HRESULT) -> Result<(), PlatformError> {
    match result {
        E_ACCESSDENIED => Err(failed(operation, "administrator rights are needed")),
        other => other.ok().map_err(|e| failed(operation, e.message())),
    }
}

/// A network interface that packets can be captured on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureSource {
    pub id: u32,
    pub name: String,
}

/// A packet as it passed a network interface.
#[derive(Debug, Clone, Copy)]
pub struct CapturedPacket<'a> {
    pub source: u32,
    /// Raw Windows time.
    pub filetime: u64,
    pub outgoing: bool,
    /// `false` when the data starts with the IP header, as on many VPN interfaces.
    pub ethernet: bool,
    pub data: &'a [u8],
}

/// What is delivered while capturing, on a thread of Windows.
#[derive(Debug, Clone, Copy)]
pub enum CaptureEvent<'a> {
    Packet(CapturedPacket<'a>),
    /// Windows had to leave out this many packets.
    Missed(u64),
}

type Deliver = Box<dyn Fn(CaptureEvent) + Send + Sync>;

struct Monitor {
    api: Api,
    handle: Handle,
}

impl Monitor {
    fn open() -> Result<Self, PlatformError> {
        let api = Api::load()?;
        let mut handle = ptr::null_mut();
        // SAFETY: `handle` is writable, and the reserved argument is null as required.
        let result = unsafe { (api.initialize)(API_VERSION, ptr::null_mut(), &raw mut handle) };
        check("Opening Packet Monitor", result)?;
        Ok(Self { api, handle })
    }

    /// The buffer holds the specifications that the pointers lead to.
    fn sources(&self) -> Result<(Vec<u64>, Vec<*const SourceSpecification>), PlatformError> {
        let operation = "Listing network interfaces";
        let mut needed = 0;
        let list = |capacity: usize, needed: &mut usize, buffer: *mut u8| {
            // SAFETY: `buffer` has `capacity` bytes, or is null with a capacity of zero.
            unsafe {
                (self.api.sources)(self.handle, NETWORK_INTERFACES, 0, capacity, needed, buffer)
            }
        };
        let first = list(0, &mut needed, ptr::null_mut());
        if needed == 0 {
            check(operation, first)?;
            return Ok((Vec::new(), Vec::new()));
        }
        // Room for interfaces that appear in between. Aligned for the pointers inside.
        let mut buffer = vec![0_u64; needed.div_ceil(8) + 1_024];
        let bytes = buffer.len() * 8;
        check(
            operation,
            list(bytes, &mut needed, buffer.as_mut_ptr().cast()),
        )?;
        let start = buffer.as_ptr() as usize;
        // SAFETY: the buffer begins with the number of entries.
        let count = unsafe { buffer.as_ptr().cast::<u32>().read() } as usize;
        let count = count.min(buffer.len() - 1);
        // SAFETY: the pointers follow at the next multiple of eight, within the buffer.
        let entries: Vec<*const SourceSpecification> =
            unsafe { slice::from_raw_parts(buffer.as_ptr().add(1).cast(), count) }.to_vec();
        let size = size_of::<SourceSpecification>();
        let valid = entries.iter().all(|entry| {
            let at = *entry as usize;
            at >= start
                && at + size <= start + bytes
                && at.is_multiple_of(align_of::<SourceSpecification>())
        });
        // The lengths of the names are not documented, so a different layout is noticed here.
        let spacing = entries.windows(2).all(|pair| {
            let distance = (pair[1] as usize).wrapping_sub(pair[0] as usize);
            distance == size
        });
        if !valid || !spacing {
            return Err(failed(operation, "Windows used an unknown format"));
        }
        Ok((buffer, entries))
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // SAFETY: both were opened by `open`, and nothing uses them any more.
        unsafe {
            (self.api.uninitialize)(self.handle);
            let _ = FreeLibrary(self.api.library);
        }
    }
}

fn text(characters: &[u16]) -> String {
    let end = characters.iter().position(|c| *c == 0);
    String::from_utf16_lossy(&characters[..end.unwrap_or(characters.len())])
}

/// Interfaces that can be captured. Needs administrator rights.
pub fn capture_sources() -> Result<Vec<CaptureSource>, PlatformError> {
    let monitor = Monitor::open()?;
    let (_buffer, entries) = monitor.sources()?;
    Ok(entries
        .into_iter()
        .map(|entry| {
            // SAFETY: `sources` checked that the entry lies within `_buffer`.
            let entry = unsafe { &*entry };
            let (name, description) = (text(&entry.name), text(&entry.description));
            CaptureSource {
                id: entry.id,
                name: if description.is_empty() {
                    name
                } else {
                    description
                },
            }
        })
        .collect())
}

/// Captures until it is dropped.
pub struct PacketCapture {
    monitor: Monitor,
    session: Handle,
    stream: Handle,
    /// Used by the callback until the stream is closed.
    deliver: *mut Deliver,
}

// SAFETY: the handles are not bound to a thread, and `deliver` is `Send` and `Sync`.
unsafe impl Send for PacketCapture {}

impl PacketCapture {
    /// Captures on one interface, or on all of them. Needs administrator rights.
    pub fn start(
        source: Option<u32>,
        deliver: impl Fn(CaptureEvent) + Send + Sync + 'static,
    ) -> Result<Self, PlatformError> {
        let monitor = Monitor::open()?;
        // From here on, dropping `capture` undoes what was done so far.
        let mut capture = Self {
            monitor,
            session: ptr::null_mut(),
            stream: ptr::null_mut(),
            deliver: Box::into_raw(Box::new(Box::new(deliver))),
        };
        let (api, handle) = (&capture.monitor.api, capture.monitor.handle);
        let name = HSTRING::from("RustRaven");
        // SAFETY: the handle is open, and the name and the result live through the call.
        let result = unsafe {
            (api.create_session)(handle, PCWSTR(name.as_ptr()), &raw mut capture.session)
        };
        check("Starting a capture", result)?;

        let (_buffer, entries) = capture.monitor.sources()?;
        let mut added = 0;
        for entry in entries {
            // SAFETY: `sources` checked that the entry lies within `_buffer`.
            let id = unsafe { (*entry).id };
            if source.is_none_or(|wanted| wanted == id) {
                // SAFETY: the session is open and the entry is valid.
                let result = unsafe { (api.add_source)(capture.session, entry) };
                check("Choosing the interface", result)?;
                added += 1;
            }
        }
        // Without a source, Windows would report packets of every network component.
        if added == 0 {
            return Err(failed("Starting a capture", "the interface is not there"));
        }

        let configuration = StreamConfiguration {
            context: capture.deliver.cast(),
            on_event: None,
            on_data: Some(on_data),
            buffer_multiplier: BUFFERS,
            truncation: LONGEST,
        };
        // SAFETY: the configuration lives through the call. The context it names is only
        // freed after the stream was closed.
        let result = unsafe {
            (api.create_stream)(handle, &raw const configuration, &raw mut capture.stream)
        };
        check("Opening the packet stream", result)?;
        // SAFETY: both handles are open.
        let result = unsafe { (api.attach)(capture.session, capture.stream) };
        check("Opening the packet stream", result)?;
        // SAFETY: the session is open.
        let result = unsafe { (api.set_active)(capture.session, 1) };
        check("Starting a capture", result)?;
        Ok(capture)
    }
}

impl Drop for PacketCapture {
    fn drop(&mut self) {
        let api = &self.monitor.api;
        // SAFETY: each handle is closed once, and only if it was opened. The callback is
        // freed last, when no stream can call it.
        unsafe {
            if !self.session.is_null() {
                let _ = (api.set_active)(self.session, 0);
            }
            if !self.stream.is_null() {
                (api.close_stream)(self.stream);
            }
            if !self.session.is_null() {
                (api.close_session)(self.session);
            }
            drop(Box::from_raw(self.deliver));
        }
    }
}

const TRANSMITTED: [u16; 3] = [2, 4, 6];
const TYPE_ETHERNET: u16 = 1;
const TYPE_IP: u16 = 3;

unsafe extern "system" fn on_data(context: *mut c_void, descriptor: *const Descriptor) {
    if context.is_null() || descriptor.is_null() {
        return;
    }
    // SAFETY: Windows passes a valid descriptor and the context given to `create_stream`.
    let (deliver, d) = unsafe { (&*context.cast::<Deliver>(), &*descriptor) };
    // A panic must not reach Windows' code, which would end the whole program.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let missed = u64::from(d.missed_write) + u64::from(d.missed_read);
        if missed > 0 {
            deliver(CaptureEvent::Missed(missed));
        }
        if d.data.is_null() {
            return;
        }
        // SAFETY: `data` has `data_size` bytes during this call.
        let data = unsafe { slice::from_raw_parts(d.data, d.data_size as usize) };
        if let Some(packet) = read_packet(data, d) {
            deliver(CaptureEvent::Packet(packet));
        }
    }));
}

fn read_packet<'a>(data: &'a [u8], d: &Descriptor) -> Option<CapturedPacket<'a>> {
    let at = d.metadata_offset as usize;
    let metadata = data.get(at..at.checked_add(size_of::<Metadata>())?)?;
    // SAFETY: the slice has the size of the structure, which is valid for any content.
    let metadata = unsafe { metadata.as_ptr().cast::<Metadata>().read_unaligned() };
    let start = d.packet_offset as usize;
    let packet = data.get(start..start.checked_add(d.packet_length as usize)?)?;
    // One packet passes several points of an interface. The first one is enough.
    if metadata.appearance > 1 || !matches!(metadata.packet_type, TYPE_ETHERNET | TYPE_IP) {
        return None;
    }
    // Copied, because fields without gaps cannot be borrowed.
    let direction = metadata.direction;
    Some(CapturedPacket {
        source: u32::from(metadata.component),
        filetime: u64::try_from(metadata.timestamp).ok()?,
        outgoing: TRANSMITTED.contains(&direction),
        ethernet: metadata.packet_type == TYPE_ETHERNET,
        data: packet,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// `cargo test -p rustraven-platform packets_arrive -- --ignored --nocapture`, as
    /// administrator.
    #[test]
    #[ignore = "needs administrator rights and network traffic"]
    fn packets_arrive() {
        let sources = capture_sources().unwrap_or_else(|e| panic!("{e}"));
        println!("{sources:#?}");
        let seen = Arc::new(Mutex::new((0_u64, 0_u64, Vec::new())));
        let sink = Arc::clone(&seen);
        let capture = PacketCapture::start(None, move |event| {
            let mut seen = sink.lock().unwrap_or_else(|e| e.into_inner());
            match event {
                CaptureEvent::Missed(count) => seen.1 += count,
                CaptureEvent::Packet(p) => {
                    seen.0 += 1;
                    if seen.2.len() < 25 {
                        let start = &p.data[..p.data.len().min(40)];
                        seen.2.push(format!(
                            "{} {} out={} eth={} len={} {start:02x?}",
                            p.source,
                            p.filetime,
                            p.outgoing,
                            p.ethernet,
                            p.data.len()
                        ));
                    }
                }
            }
        })
        .unwrap_or_else(|e| panic!("{e}"));
        std::thread::sleep(std::time::Duration::from_secs(4));
        drop(capture);
        let seen = seen.lock().unwrap_or_else(|e| e.into_inner());
        println!(
            "{} packets, {} missed\n{}",
            seen.0,
            seen.1,
            seen.2.join("\n")
        );
        assert!(seen.0 > 0);
    }

    #[test]
    fn a_standard_user_is_told_what_is_missing() {
        match capture_sources() {
            Ok(_) => {} // Running as administrator.
            Err(error) => assert!(!error.message.is_empty(), "{error}"),
        }
    }

    #[test]
    fn damaged_descriptors_are_ignored() {
        let data = [0_u8; 64];
        let descriptor = |metadata_offset, packet_offset, packet_length| Descriptor {
            data: data.as_ptr(),
            data_size: 64,
            metadata_offset,
            packet_offset,
            packet_length,
            missed_write: 0,
            missed_read: 0,
        };
        for d in [
            descriptor(60, 0, 10),
            descriptor(u32::MAX, 0, 10),
            descriptor(0, 60, 10),
            descriptor(0, u32::MAX, u32::MAX),
        ] {
            assert!(read_packet(&data, &d).is_none());
        }
    }
}
