use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::{
    Win32::{
        Foundation::LUID,
        Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND, IDXGIFactory1,
        },
        System::Performance::{
            PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
            PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
            PdhGetFormattedCounterArrayW, PdhOpenQueryW,
        },
    },
    core::{HSTRING, PCWSTR},
};

use super::nvml::Nvml;
use crate::{PlatformError, windows_impl::failed};

const PDH_OK: u32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GpuInfo {
    pub name: String,
    pub vendor: GpuVendor,
    #[ts(type = "number")]
    pub dedicated_bytes: u64,
    #[ts(type = "number | null")]
    pub dedicated_used_bytes: Option<u64>,
    /// System memory that the GPU may use as well.
    #[ts(type = "number")]
    pub shared_bytes: u64,
    #[ts(type = "number | null")]
    pub shared_used_bytes: Option<u64>,
    /// The busiest engine, as in Task Manager. `None` until two reads have happened.
    pub usage_percent: Option<f32>,
    /// Only NVIDIA's driver offers this without administrator rights.
    pub temperature_celsius: Option<u32>,
    pub cuda_cores: Option<u32>,
    pub driver_version: Option<String>,
}

pub(super) struct GpuMonitor {
    counters: Option<Counters>,
    nvml: Option<Nvml>,
}

impl GpuMonitor {
    pub(super) fn new() -> Self {
        Self {
            counters: Counters::open(),
            nvml: Nvml::load(),
        }
    }

    pub(super) fn read(&mut self) -> Result<Vec<GpuInfo>, PlatformError> {
        let usage = self
            .counters
            .as_ref()
            .map(Counters::read)
            .unwrap_or_default();
        // SAFETY: creating the factory has no preconditions.
        let factory: IDXGIFactory1 =
            unsafe { CreateDXGIFactory1() }.map_err(failed("CreateDXGIFactory1"))?;
        let mut gpus = Vec::new();
        for index in 0.. {
            // SAFETY: the factory is valid; an index past the end returns NOT_FOUND.
            let adapter = match unsafe { factory.EnumAdapters1(index) } {
                Ok(adapter) => adapter,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(error) => return Err(failed("EnumAdapters1")(error)),
            };
            // SAFETY: the adapter is valid.
            let desc = unsafe { adapter.GetDesc1() }.map_err(failed("GetDesc1"))?;
            // Windows' own software renderer is not hardware.
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let vendor = match desc.VendorId {
                0x10DE => GpuVendor::Nvidia,
                0x1002 | 0x1022 => GpuVendor::Amd,
                0x8086 => GpuVendor::Intel,
                _ => GpuVendor::Other,
            };
            let end = desc.Description.iter().position(|c| *c == 0).unwrap_or(128);
            let luid = luid_text(desc.AdapterLuid);
            let nvidia = self
                .nvml
                .as_ref()
                .filter(|_| vendor == GpuVendor::Nvidia)
                .and_then(|nvml| nvml.device(desc.DeviceId << 16 | desc.VendorId));
            gpus.push(GpuInfo {
                name: String::from_utf16_lossy(&desc.Description[..end]),
                vendor,
                dedicated_bytes: desc.DedicatedVideoMemory as u64,
                dedicated_used_bytes: usage.dedicated.get(&luid).map(|v| *v as u64),
                shared_bytes: desc.SharedSystemMemory as u64,
                shared_used_bytes: usage.shared.get(&luid).map(|v| *v as u64),
                usage_percent: usage.engines.get(&luid).map(|v| v.clamp(0.0, 100.0) as f32),
                temperature_celsius: nvidia.as_ref().and_then(|d| d.temperature),
                cuda_cores: nvidia.as_ref().and_then(|d| d.cuda_cores),
                driver_version: nvidia.and_then(|d| d.driver_version),
            });
        }
        // Virtual displays, such as those of remote desktop tools, present copies of the
        // real GPU. Windows only counts usage for real ones.
        if gpus.iter().any(|gpu| gpu.dedicated_used_bytes.is_some()) {
            gpus.retain(|gpu| gpu.dedicated_used_bytes.is_some());
        }
        Ok(gpus)
    }
}

/// The form in which performance counters name an adapter.
fn luid_text(luid: LUID) -> String {
    format!("luid_0x{:08x}_0x{:08x}", luid.HighPart, luid.LowPart)
}

#[derive(Default)]
struct Usage {
    engines: HashMap<String, f64>,
    dedicated: HashMap<String, f64>,
    shared: HashMap<String, f64>,
}

/// Windows' performance counters, which cover every vendor.
struct Counters {
    query: PDH_HQUERY,
    engines: PDH_HCOUNTER,
    dedicated: PDH_HCOUNTER,
    shared: PDH_HCOUNTER,
}

// SAFETY: PDH query handles are not tied to a thread, and `Counters` is only used through
// one owner at a time.
unsafe impl Send for Counters {}

impl Counters {
    /// `None` when the counters are missing, for example on Windows versions before 1709.
    fn open() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: `query` is writable and a null source means live data.
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != PDH_OK {
            return None;
        }
        let mut counters = Self {
            query,
            engines: PDH_HCOUNTER::default(),
            dedicated: PDH_HCOUNTER::default(),
            shared: PDH_HCOUNTER::default(),
        };
        let added = [
            (
                r"\GPU Engine(*)\Utilization Percentage",
                &mut counters.engines,
            ),
            (
                r"\GPU Adapter Memory(*)\Dedicated Usage",
                &mut counters.dedicated,
            ),
            (r"\GPU Adapter Memory(*)\Shared Usage", &mut counters.shared),
        ]
        .into_iter()
        .all(|(path, counter)| {
            // SAFETY: the query is open, the path outlives the call, `counter` is writable.
            unsafe { PdhAddEnglishCounterW(query, &HSTRING::from(path), 0, counter) == PDH_OK }
        });
        if !added {
            return None;
        }
        // Rates need an earlier sample to compare with.
        // SAFETY: the query is open.
        unsafe { PdhCollectQueryData(query) };
        Some(counters)
    }

    fn read(&self) -> Usage {
        // SAFETY: the query stays open as long as `self`.
        if unsafe { PdhCollectQueryData(self.query) } != PDH_OK {
            return Usage::default();
        }
        let memory = |counter| {
            let mut totals = HashMap::new();
            for (name, value) in values(counter) {
                if let Some(luid) = luid_in(&name) {
                    *totals.entry(luid).or_default() += value;
                }
            }
            totals
        };
        Usage {
            engines: busiest_engines(&values(self.engines)),
            dedicated: memory(self.dedicated),
            shared: memory(self.shared),
        }
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        // SAFETY: the query was opened in `open` and is closed once.
        unsafe { PdhCloseQuery(self.query) };
    }
}

fn values(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    let (mut bytes, mut count) = (0u32, 0u32);
    // SAFETY: without a buffer the call only reports the size needed.
    let status = unsafe {
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None)
    };
    if status != PDH_MORE_DATA {
        return Vec::new();
    }
    let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
    let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    // SAFETY: `buffer` is writable for `bytes` bytes and aligned to eight, as items need.
    let status = unsafe {
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(items))
    };
    if status != PDH_OK {
        return Vec::new();
    }
    // SAFETY: the call wrote `count` items, whose names point into the same buffer.
    let items = unsafe { std::slice::from_raw_parts(items, count as usize) };
    items
        .iter()
        // An instance that ended between samples has an error status and no value.
        .filter(|item| item.FmtValue.CStatus == PDH_OK)
        .filter_map(|item| {
            // SAFETY: names are null-terminated, and PDH_FMT_DOUBLE fills `doubleValue`.
            unsafe {
                Some((
                    item.szName.to_string().ok()?,
                    item.FmtValue.Anonymous.doubleValue,
                ))
            }
        })
        .collect()
}

/// Extracts `luid_0x…_0x…` from an instance name, in lower case.
fn luid_in(name: &str) -> Option<String> {
    let name = name.to_ascii_lowercase();
    let start = name.find("luid_")?;
    name.get(start..start + "luid_0x00000000_0x00000000".len())
        .map(str::to_owned)
}

/// Adds up each engine's use by all processes, then takes the busiest engine per adapter.
fn busiest_engines(values: &[(String, f64)]) -> HashMap<String, f64> {
    let mut engines: HashMap<&str, f64> = HashMap::new();
    for (name, value) in values {
        // Names look like pid_4_luid_0x…_0x…_phys_0_eng_3_engtype_3D.
        if let Some(start) = name.find("luid_") {
            *engines.entry(&name[start..]).or_default() += value;
        }
    }
    let mut busiest: HashMap<String, f64> = HashMap::new();
    for (engine, value) in engines {
        if let Some(luid) = luid_in(engine) {
            let most = busiest.entry(luid).or_default();
            *most = most.max(value);
        }
    }
    busiest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_add_up_per_engine_and_the_busiest_engine_counts() {
        let luid = "luid_0x00000000_0x00016278";
        let engine = |pid: u32, engine: u32| {
            format!("pid_{pid}_LUID_0x00000000_0x00016278_phys_0_eng_{engine}_engtype_x")
                .replace("LUID", "luid")
        };
        let values = [
            (engine(1, 0), 20.0),
            (engine(2, 0), 15.0),
            (engine(1, 3), 30.0),
        ];
        assert_eq!(
            busiest_engines(&values),
            HashMap::from([(luid.to_owned(), 35.0)])
        );
    }

    #[test]
    fn adapter_names_match_the_counters() {
        let luid = LUID {
            LowPart: 0x1944c,
            HighPart: 0,
        };
        assert_eq!(
            luid_in("luid_0x00000000_0x0001944C_phys_0"),
            Some(luid_text(luid))
        );
        assert_eq!(luid_in("luid_0x1"), None);
    }
}
