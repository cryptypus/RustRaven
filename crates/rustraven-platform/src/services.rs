//! Services and drivers that are registered with Windows.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA},
        System::Services::{
            CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, ENUM_SERVICE_TYPE,
            EnumServicesStatusExW, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW,
            QueryServiceConfig2W, QueryServiceConfigW, SC_ENUM_PROCESS_INFO, SC_HANDLE,
            SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_AUTO_START,
            SERVICE_BOOT_START, SERVICE_CONFIG, SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
            SERVICE_CONFIG_DESCRIPTION, SERVICE_DELAYED_AUTO_START_INFO, SERVICE_DEMAND_START,
            SERVICE_DESCRIPTIONW, SERVICE_DISABLED, SERVICE_DRIVER, SERVICE_PAUSED,
            SERVICE_QUERY_CONFIG, SERVICE_RUNNING, SERVICE_START_TYPE, SERVICE_STATE_ALL,
            SERVICE_STATUS_CURRENT_STATE, SERVICE_STOPPED, SERVICE_SYSTEM_START, SERVICE_WIN32,
        },
    },
    core::PWSTR,
};

use crate::{Detail, PlatformError, refusal::Refusal, windows_impl::failed};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ServiceInfo {
    /// Identifies the service, ignoring case.
    pub name: String,
    pub display_name: String,
    pub kind: ServiceKind,
    pub state: ServiceState,
    /// Only while the service runs in a process. Drivers do not.
    pub pid: Option<u32>,
    pub start: Detail<StartType>,
    /// Program and arguments, or the driver's file, as registered. `None` for drivers
    /// whose file follows from their name.
    pub command: Detail<Option<String>>,
    /// Account the service runs as. `None` for most drivers.
    pub account: Detail<Option<String>>,
    pub description: Detail<Option<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ServiceKind {
    Service,
    Driver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ServiceState {
    Running,
    Stopped,
    Paused,
    /// Starting, stopping, pausing or resuming.
    Changing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum StartType {
    /// Loaded by the boot loader.
    Boot,
    /// Started while Windows initialises.
    System,
    Automatic,
    /// Started automatically, shortly after the others.
    AutomaticDelayed,
    Manual,
    Disabled,
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by a successful open call and is closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

/// Every service and driver. Settings that Windows refuses say so for each service.
pub fn services() -> Result<Vec<ServiceInfo>, PlatformError> {
    // SAFETY: null names mean this computer and its active database.
    let manager = unsafe {
        OpenSCManagerW(
            None,
            None,
            SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE,
        )
    }
    .map_err(failed("OpenSCManagerW"))?;
    let manager = Handle(manager);
    let types = SERVICE_WIN32 | SERVICE_DRIVER;
    let mut buffer = vec![0u64; 32 * 1024];
    let mut services = Vec::new();
    let mut resume = 0u32;
    loop {
        let mut needed = 0u32;
        let mut count = 0u32;
        // SAFETY: the byte view covers exactly the memory of `buffer`, for which every bit
        // pattern is valid, and it ends before `buffer` is used again.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(
                buffer.as_mut_ptr().cast::<u8>(),
                size_of_val(buffer.as_slice()),
            )
        };
        // SAFETY: `manager` is open and all outputs are writable. The buffer is aligned to
        // eight, as the structures in it require.
        let result = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                types,
                SERVICE_STATE_ALL,
                Some(bytes),
                &mut needed,
                &mut count,
                Some(&mut resume),
                None,
            )
        };
        let more = match result {
            Ok(()) => false,
            Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => true,
            Err(error) => return Err(failed("EnumServicesStatusExW")(error)),
        };
        // SAFETY: Windows wrote `count` structures to the start of the buffer.
        let entries = unsafe {
            std::slice::from_raw_parts(
                buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                count as usize,
            )
        };
        services.extend(entries.iter().map(|entry| describe(&manager, entry)));
        if !more {
            return Ok(services);
        }
        if count == 0 {
            // Not even one service fits, so `needed` is larger than the buffer.
            buffer.resize(buffer.len() + (needed as usize).div_ceil(8), 0);
        }
    }
}

fn describe(manager: &Handle, entry: &ENUM_SERVICE_STATUS_PROCESSW) -> ServiceInfo {
    let status = &entry.ServiceStatusProcess;
    let service = open(manager, entry.lpServiceName);
    let config = service.as_ref().map_err(copy).and_then(config);
    let field = |value: fn(&Config) -> Option<String>| match &config {
        Ok(config) => Detail::Known {
            value: value(config),
        },
        Err(refusal) => Err(copy(refusal)).into(),
    };
    ServiceInfo {
        name: text(entry.lpServiceName).unwrap_or_default(),
        display_name: text(entry.lpDisplayName).unwrap_or_default(),
        kind: kind(status.dwServiceType),
        state: state(status.dwCurrentState),
        pid: Some(status.dwProcessId).filter(|pid| *pid != 0),
        start: match (&service, &config) {
            (Ok(service), Ok(config)) => start_type(service, config.start).into(),
            (Err(refusal), _) | (_, Err(refusal)) => Err(copy(refusal)).into(),
        },
        command: field(|config| config.command.clone()),
        account: field(|config| config.account.clone()),
        description: service.as_ref().map_err(copy).and_then(description).into(),
    }
}

fn copy(refusal: &Refusal) -> Refusal {
    match refusal {
        Refusal::AccessDenied => Refusal::AccessDenied,
        Refusal::Other(reason) => Refusal::Other(reason.clone()),
    }
}

fn open(manager: &Handle, name: PWSTR) -> Result<Handle, Refusal> {
    // SAFETY: `manager` is open and `name` is a string from the list of services.
    let service = unsafe { OpenServiceW(manager.0, name, SERVICE_QUERY_CONFIG) }?;
    Ok(Handle(service))
}

fn kind(kind: ENUM_SERVICE_TYPE) -> ServiceKind {
    if (kind & SERVICE_DRIVER).0 != 0 {
        ServiceKind::Driver
    } else {
        ServiceKind::Service
    }
}

fn state(state: SERVICE_STATUS_CURRENT_STATE) -> ServiceState {
    match state {
        SERVICE_RUNNING => ServiceState::Running,
        SERVICE_STOPPED => ServiceState::Stopped,
        SERVICE_PAUSED => ServiceState::Paused,
        _ => ServiceState::Changing,
    }
}

struct Config {
    start: SERVICE_START_TYPE,
    command: Option<String>,
    account: Option<String>,
}

fn config(service: &Handle) -> Result<Config, Refusal> {
    // Windows documents 8 KB as the most this call can need.
    let mut buffer = [0u64; 1024];
    let mut needed = 0u32;
    // SAFETY: `service` is open for this query, and `buffer` is writable for the given size
    // and aligned for the structure.
    unsafe {
        QueryServiceConfigW(
            service.0,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut needed,
        )
    }?;
    // SAFETY: the call succeeded, so the buffer starts with this structure.
    let config = unsafe { &*buffer.as_ptr().cast::<QUERY_SERVICE_CONFIGW>() };
    Ok(Config {
        start: config.dwStartType,
        command: text(config.lpBinaryPathName),
        account: text(config.lpServiceStartName),
    })
}

fn start_type(service: &Handle, start: SERVICE_START_TYPE) -> Result<StartType, Refusal> {
    Ok(match start {
        SERVICE_BOOT_START => StartType::Boot,
        SERVICE_SYSTEM_START => StartType::System,
        SERVICE_DEMAND_START => StartType::Manual,
        SERVICE_DISABLED => StartType::Disabled,
        SERVICE_AUTO_START => {
            let buffer = config2(service, SERVICE_CONFIG_DELAYED_AUTO_START_INFO)?;
            // SAFETY: for this level the buffer starts with this structure. `config2`
            // returns at least 8 KB, aligned to eight.
            let info = unsafe { &*buffer.as_ptr().cast::<SERVICE_DELAYED_AUTO_START_INFO>() };
            if info.fDelayedAutostart.as_bool() {
                StartType::AutomaticDelayed
            } else {
                StartType::Automatic
            }
        }
        other => {
            return Err(Refusal::Other(format!(
                "Windows reported start type {}, which is not documented",
                other.0
            )));
        }
    })
}

fn description(service: &Handle) -> Result<Option<String>, Refusal> {
    let buffer = config2(service, SERVICE_CONFIG_DESCRIPTION)?;
    // SAFETY: for this level the buffer starts with this structure. `config2` returns at
    // least 8 KB, aligned to eight.
    let description = unsafe { &*buffer.as_ptr().cast::<SERVICE_DESCRIPTIONW>() };
    Ok(text(description.lpDescription))
}

fn config2(service: &Handle, level: SERVICE_CONFIG) -> Result<Vec<u64>, Refusal> {
    let mut buffer = vec![0u64; 1024];
    loop {
        // SAFETY: the byte view covers exactly the memory of `buffer`, for which every bit
        // pattern is valid, and it ends before `buffer` is used again.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(
                buffer.as_mut_ptr().cast::<u8>(),
                size_of_val(buffer.as_slice()),
            )
        };
        let size = bytes.len();
        let mut needed = 0u32;
        // SAFETY: `service` is open for this query and both outputs are writable.
        let result = unsafe { QueryServiceConfig2W(service.0, level, Some(bytes), &mut needed) };
        match result {
            Ok(()) => return Ok(buffer),
            Err(error)
                if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                    && needed as usize > size =>
            {
                buffer.resize((needed as usize).div_ceil(8), 0);
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// Reads a string inside a structure that a call above has just filled in.
fn text(text: PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: Windows terminates its strings with a null, and they are in the same buffer as
    // the structure, which every caller still holds.
    let text = String::from_utf16_lossy(unsafe { text.as_wide() });
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(all: &'a [ServiceInfo], name: &str) -> &'a ServiceInfo {
        let mut found = all.iter().filter(|s| s.name.eq_ignore_ascii_case(name));
        let service = found.next().unwrap();
        assert!(found.next().is_none(), "{name} is listed twice");
        service
    }

    #[test]
    fn well_known_services_are_described() {
        let all = services().unwrap();
        // The remote procedure call service cannot be stopped or disabled.
        let rpc = find(&all, "RpcSs");
        assert_eq!(
            (rpc.kind, rpc.state),
            (ServiceKind::Service, ServiceState::Running)
        );
        assert!(rpc.pid.is_some());
        assert_eq!(rpc.start.known(), Some(&StartType::Automatic));
        let command = rpc.command.known().unwrap().as_ref().unwrap();
        assert!(command.to_lowercase().contains("svchost.exe"), "{command}");
        assert_eq!(
            rpc.account.known().unwrap().as_deref(),
            Some(r"NT AUTHORITY\NetworkService")
        );
        assert!(rpc.description.known().unwrap().is_some());

        let driver = find(&all, "NTFS");
        assert_eq!(
            (driver.kind, driver.state, driver.pid),
            (ServiceKind::Driver, ServiceState::Running, None)
        );
    }
}
