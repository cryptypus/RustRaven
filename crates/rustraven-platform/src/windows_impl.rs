use windows::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        Foundation::{CloseHandle, ERROR_ACCESS_DENIED, HANDLE},
        Security::{
            CheckTokenMembership, CreateWellKnownSid, GetTokenInformation, PSID,
            SECURITY_MAX_SID_SIZE, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
            WELL_KNOWN_SID_TYPE, WinBuiltinPerfLoggingUsersSid,
        },
        System::{
            EventLog::{EVT_HANDLE, EvtClose, EvtQuery, EvtQueryChannelPath},
            SystemInformation::{
                ComputerNamePhysicalDnsHostname, GetComputerNameExW, GetNativeSystemInfo,
                OSVERSIONINFOW, PROCESSOR_ARCHITECTURE_AMD64, PROCESSOR_ARCHITECTURE_ARM64,
                PROCESSOR_ARCHITECTURE_INTEL, SYSTEM_INFO,
            },
            Threading::{
                ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetCurrentProcess, OpenProcessToken,
            },
        },
    },
    core::{BOOL, HSTRING, PWSTR, w},
};

use crate::{
    Availability, Capability, HostInfo, PlatformError,
    registry::{self, CURRENT_VERSION},
};

/// Windows 11 still reports "Windows 10" as its product name in the registry.
const FIRST_WINDOWS_11_BUILD: u32 = 22_000;

pub(crate) fn failed(operation: &'static str) -> impl Fn(windows::core::Error) -> PlatformError {
    move |error| PlatformError {
        operation,
        message: error.message(),
    }
}

pub fn host_info() -> Result<HostInfo, PlatformError> {
    let version = os_version()?;
    let product =
        registry::string(CURRENT_VERSION, "ProductName").unwrap_or_else(|| "Windows".to_owned());
    let os_name = if version.dwBuildNumber >= FIRST_WINDOWS_11_BUILD {
        product.replacen("Windows 10", "Windows 11", 1)
    } else {
        product
    };
    let mut os_build = format!(
        "{}.{}.{}",
        version.dwMajorVersion, version.dwMinorVersion, version.dwBuildNumber
    );
    if let Some(revision) = registry::dword(CURRENT_VERSION, "UBR") {
        os_build.push_str(&format!(".{revision}"));
    }

    Ok(HostInfo {
        computer_name: computer_name()?,
        os_name,
        os_release: registry::string(CURRENT_VERSION, "DisplayVersion"),
        os_build,
        architecture: architecture(),
        logical_processors: logical_processors(),
    })
}

/// Across all processor groups, unlike `std::thread::available_parallelism`.
pub fn logical_processors() -> u32 {
    // SAFETY: the call only takes a value.
    unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }
}

pub(crate) fn architecture() -> String {
    let mut system = SYSTEM_INFO::default();
    // SAFETY: `system` is a valid, writable SYSTEM_INFO.
    unsafe { GetNativeSystemInfo(&mut system) };
    // SAFETY: every variant of this union is plain integer data filled in by the call above.
    match unsafe { system.Anonymous.Anonymous.wProcessorArchitecture } {
        PROCESSOR_ARCHITECTURE_AMD64 => "x64".to_owned(),
        PROCESSOR_ARCHITECTURE_ARM64 => "ARM64".to_owned(),
        PROCESSOR_ARCHITECTURE_INTEL => "x86".to_owned(),
        other => format!("unrecognised ({})", other.0),
    }
}

fn os_version() -> Result<OSVERSIONINFOW, PlatformError> {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is writable and carries its own size, as the call requires.
    unsafe { RtlGetVersion(&mut info) }
        .ok()
        .map_err(failed("RtlGetVersion"))?;
    Ok(info)
}

fn computer_name() -> Result<String, PlatformError> {
    // DNS host names are limited to 63 characters; 256 also covers the terminator.
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    // SAFETY: `length` holds the capacity of `buffer` in UTF-16 units.
    unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut length,
        )
    }
    .map_err(failed("GetComputerNameExW"))?;
    Ok(String::from_utf16_lossy(&buffer[..length as usize]))
}

pub(crate) struct OwnedHandle(pub(crate) HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by a successful open call and is closed once.
        // Closing a valid handle cannot fail in a way that could be handled here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Whether this process runs with full administrator rights.
pub fn is_elevated() -> Result<bool, PlatformError> {
    let mut token = HANDLE::default();
    // SAFETY: GetCurrentProcess returns a pseudo-handle that is always valid, and
    // `token` is writable.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(failed("OpenProcessToken"))?;
    let token = OwnedHandle(token);

    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0u32;
    // SAFETY: the buffer is a TOKEN_ELEVATION and its exact size is passed with it.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    }
    .map_err(failed("GetTokenInformation"))?;
    Ok(elevation.TokenIsElevated != 0)
}

fn is_member_of(group: WELL_KNOWN_SID_TYPE) -> Result<bool, PlatformError> {
    // u64 elements keep the buffer aligned for the SID structure.
    let mut buffer = [0u64; (SECURITY_MAX_SID_SIZE as usize).div_ceil(8)];
    let mut size = size_of_val(&buffer) as u32;
    let sid = PSID(buffer.as_mut_ptr().cast());
    // SAFETY: `sid` points to `size` writable bytes, enough for any SID.
    unsafe { CreateWellKnownSid(group, None, Some(sid), &mut size) }
        .map_err(failed("CreateWellKnownSid"))?;
    let mut member = BOOL::default();
    // SAFETY: `sid` was initialised above; a null token means the calling thread's.
    unsafe { CheckTokenMembership(None, sid, &mut member) }
        .map_err(failed("CheckTokenMembership"))?;
    Ok(member.as_bool())
}

pub fn capabilities() -> Vec<Capability> {
    vec![
        Capability {
            name: "Application event log".to_owned(),
            availability: event_log_channel("Application"),
        },
        Capability {
            name: "Security event log".to_owned(),
            availability: event_log_channel("Security"),
        },
        Capability {
            name: "Real-time ETW sessions".to_owned(),
            availability: etw_sessions(),
        },
    ]
}

/// Opens a query on the channel, which is the same access a collector needs.
fn event_log_channel(channel: &str) -> Availability {
    let path = HSTRING::from(channel);
    // SAFETY: `path` outlives the call and a null session means the local computer.
    match unsafe { EvtQuery(None, &path, w!("*"), EvtQueryChannelPath.0) } {
        Ok(query) => {
            close_event_handle(query);
            Availability::Available
        }
        Err(error) if error.code() == ERROR_ACCESS_DENIED.to_hresult() => {
            Availability::AccessDenied {
                requirement: "Administrator or Event Log Readers".to_owned(),
            }
        }
        Err(error) => Availability::Unknown {
            reason: error.message(),
        },
    }
}

fn close_event_handle(handle: EVT_HANDLE) {
    // SAFETY: the handle came from a successful EvtQuery and is closed once.
    let _ = unsafe { EvtClose(handle) };
}

/// Checks the documented group requirement. Starting a session just to test it would
/// change system state.
fn etw_sessions() -> Availability {
    let allowed = is_elevated().and_then(|elevated| {
        if elevated {
            Ok(true)
        } else {
            is_member_of(WinBuiltinPerfLoggingUsersSid)
        }
    });
    match allowed {
        Ok(true) => Availability::Available,
        Ok(false) => Availability::AccessDenied {
            requirement: "Administrator or Performance Log Users".to_owned(),
        },
        Err(error) => Availability::Unknown {
            reason: error.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_info_describes_this_machine() {
        let host = host_info().unwrap();
        assert!(!host.computer_name.is_empty());
        assert!(host.os_name.starts_with("Windows"), "{}", host.os_name);
        assert!(host.os_build.starts_with("10.0."), "{}", host.os_build);
        assert!(host.logical_processors > 0);
    }

    #[test]
    fn application_log_is_readable_by_any_user() {
        assert_eq!(event_log_channel("Application"), Availability::Available);
    }

    #[test]
    fn a_missing_channel_is_unknown_rather_than_denied() {
        assert!(matches!(
            event_log_channel("RustRaven-No-Such-Channel"),
            Availability::Unknown { .. }
        ));
    }

    #[test]
    fn elevated_processes_can_use_etw() {
        if is_elevated().unwrap() {
            assert_eq!(etw_sessions(), Availability::Available);
        }
    }
}
