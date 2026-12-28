use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::Win32::System::SystemInformation::{
    GetPhysicallyInstalledSystemMemory, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};

use crate::{PlatformError, windows_impl::failed};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MemoryInfo {
    /// Usable by Windows. Slightly less than installed, because hardware reserves some.
    #[ts(type = "number")]
    pub total_bytes: u64,
    #[ts(type = "number")]
    pub available_bytes: u64,
    /// Capacity of the memory modules, when the firmware reports it.
    #[ts(type = "number | null")]
    pub installed_bytes: Option<u64>,
}

pub(super) fn read() -> Result<MemoryInfo, PlatformError> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is writable and carries its own size.
    unsafe { GlobalMemoryStatusEx(&mut status) }.map_err(failed("GlobalMemoryStatusEx"))?;
    let mut installed_kb = 0u64;
    // SAFETY: the output is writable.
    let installed = unsafe { GetPhysicallyInstalledSystemMemory(&mut installed_kb) };
    Ok(MemoryInfo {
        total_bytes: status.ullTotalPhys,
        available_bytes: status.ullAvailPhys,
        installed_bytes: installed.ok().map(|()| installed_kb * 1024),
    })
}

pub(super) fn uptime_seconds() -> u64 {
    // SAFETY: the call takes nothing and cannot fail.
    unsafe { GetTickCount64() / 1000 }
}
