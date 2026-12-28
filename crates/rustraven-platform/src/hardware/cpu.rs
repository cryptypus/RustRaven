use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::Win32::{
    Foundation::FILETIME,
    System::{
        SystemInformation::{GetLogicalProcessorInformationEx, RelationProcessorCore},
        Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetSystemTimes},
    },
};

use crate::{
    PlatformError,
    registry::{self, FIRST_PROCESSOR},
    windows_impl::{architecture, failed},
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CpuInfo {
    pub name: Option<String>,
    pub architecture: String,
    pub cores: u32,
    pub threads: u32,
    pub base_mhz: Option<u32>,
    /// Average over all threads since the previous read. `None` on the first one.
    pub usage_percent: Option<f32>,
}

/// Total and idle time of all threads, in 100 ns.
#[derive(Clone, Copy)]
struct Times {
    idle: u64,
    total: u64,
}

pub(super) struct CpuMonitor {
    previous: Option<Times>,
}

impl CpuMonitor {
    pub(super) fn new() -> Self {
        Self {
            previous: times().ok(),
        }
    }

    pub(super) fn read(&mut self) -> Result<CpuInfo, PlatformError> {
        let now = times()?;
        let usage_percent = self.previous.and_then(|before| usage(before, now));
        self.previous = Some(now);
        Ok(CpuInfo {
            name: registry::string(FIRST_PROCESSOR, "ProcessorNameString")
                .map(|name| name.split_whitespace().collect::<Vec<_>>().join(" ")),
            architecture: architecture(),
            cores: core_count()?,
            // SAFETY: the call only takes a value.
            threads: unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) },
            base_mhz: registry::dword(FIRST_PROCESSOR, "~MHz"),
            usage_percent,
        })
    }
}

fn usage(before: Times, now: Times) -> Option<f32> {
    let total = now.total.checked_sub(before.total).filter(|t| *t > 0)?;
    let idle = now.idle.saturating_sub(before.idle).min(total);
    Some(((total - idle) as f64 / total as f64 * 100.0) as f32)
}

fn times() -> Result<Times, PlatformError> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    // SAFETY: all three outputs are writable.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }
        .map_err(failed("GetSystemTimes"))?;
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Ok(Times {
        idle: ticks(idle),
        // Kernel time already includes idle time.
        total: ticks(kernel) + ticks(user),
    })
}

fn core_count() -> Result<u32, PlatformError> {
    let mut bytes = 0u32;
    // The first call fails by design and reports the size needed.
    // SAFETY: no buffer is passed and `bytes` is writable.
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut bytes) };
    let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
    // SAFETY: `buffer` is writable for `bytes` bytes and aligned to eight.
    unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            Some(buffer.as_mut_ptr().cast()),
            &mut bytes,
        )
    }
    .map_err(failed("GetLogicalProcessorInformationEx"))?;

    // Records vary in length. Each starts with its kind and size, both 32 bits.
    let mut cores = 0;
    let mut offset = 0usize;
    while let Some(header) = buffer.get(offset / 8).filter(|_| offset < bytes as usize) {
        let size = (header >> 32) as usize;
        if size == 0 {
            break;
        }
        cores += 1;
        offset += size;
    }
    Ok(cores)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_is_the_share_of_time_not_idle() {
        let at = |idle, total| Times { idle, total };
        assert_eq!(usage(at(0, 0), at(75, 100)), Some(25.0));
        assert_eq!(usage(at(0, 100), at(0, 100)), None);
        assert_eq!(usage(at(0, 0), at(110, 100)), Some(0.0));
    }

    #[test]
    fn threads_match_the_standard_library() {
        let info = CpuMonitor::new().read().unwrap();
        let expected = std::thread::available_parallelism().unwrap().get();
        assert_eq!(info.threads as usize, expected);
    }
}
