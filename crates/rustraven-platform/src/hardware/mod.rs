//! Hardware facts and live usage. A value Windows does not provide is `None`; a part that
//! cannot be read at all is `Reading::Failed` with the reason.

mod cpu;
mod gpu;
mod memory;
mod nvml;
mod storage;

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    PlatformError,
    network::{AdapterMonitor, NetworkAdapter},
    registry::{self, BIOS},
};

pub use cpu::CpuInfo;
pub use gpu::{GpuInfo, GpuVendor};
pub use memory::MemoryInfo;
pub use storage::{BusKind, DiskHealth, DiskInfo, MediaKind, VolumeInfo};

/// Asking for disk health is slow, and it rarely changes.
const DISK_REFRESH: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum Reading<T> {
    Ready { value: T },
    Failed { reason: String },
}

impl<T> From<Result<T, PlatformError>> for Reading<T> {
    fn from(result: Result<T, PlatformError>) -> Self {
        match result {
            Ok(value) => Self::Ready { value },
            Err(error) => Self::Failed {
                reason: error.to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HardwareReport {
    pub cpu: Reading<CpuInfo>,
    pub memory: Reading<MemoryInfo>,
    pub gpus: Reading<Vec<GpuInfo>>,
    pub disks: Reading<Vec<DiskInfo>>,
    pub volumes: Vec<VolumeInfo>,
    pub board: BoardInfo,
    pub adapters: Reading<Vec<NetworkAdapter>>,
    #[ts(type = "number")]
    pub uptime_seconds: u64,
}

/// As written to the firmware by the manufacturer. Many leave parts empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BoardInfo {
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub bios_vendor: Option<String>,
    pub bios_version: Option<String>,
    /// In the manufacturer's own format, usually month/day/year.
    pub bios_date: Option<String>,
}

impl BoardInfo {
    fn read() -> Self {
        let value = |name| registry::string(BIOS, name).filter(|text| !is_filler(text));
        Self {
            manufacturer: value("BaseBoardManufacturer"),
            model: value("BaseBoardProduct"),
            bios_vendor: value("BIOSVendor"),
            bios_version: value("BIOSVersion"),
            bios_date: value("BIOSReleaseDate"),
        }
    }
}

/// Texts that manufacturers leave in place of a real value.
fn is_filler(text: &str) -> bool {
    let text = text.trim().to_ascii_lowercase();
    matches!(
        text.as_str(),
        "" | "default string" | "none" | "n/a" | "o.e.m."
    ) || text.starts_with("to be filled")
}

/// Keeps what is needed to turn counters into rates between two reads.
pub struct HardwareMonitor {
    cpu: cpu::CpuMonitor,
    gpu: gpu::GpuMonitor,
    adapters: AdapterMonitor,
    board: BoardInfo,
    disks: Option<(Instant, Reading<Vec<DiskInfo>>)>,
}

impl HardwareMonitor {
    pub fn new() -> Self {
        Self {
            cpu: cpu::CpuMonitor::new(),
            gpu: gpu::GpuMonitor::new(),
            adapters: AdapterMonitor::default(),
            board: BoardInfo::read(),
            disks: None,
        }
    }

    pub fn read(&mut self) -> HardwareReport {
        let disks = match &self.disks {
            Some((read_at, disks)) if read_at.elapsed() < DISK_REFRESH => disks.clone(),
            _ => {
                let disks = Reading::from(storage::disks());
                self.disks = Some((Instant::now(), disks.clone()));
                disks
            }
        };
        HardwareReport {
            cpu: self.cpu.read().into(),
            memory: memory::read().into(),
            gpus: self.gpu.read().into(),
            disks,
            volumes: storage::volumes(),
            board: self.board.clone(),
            adapters: self.adapters.read().into(),
            uptime_seconds: memory::uptime_seconds(),
        }
    }
}

impl Default for HardwareMonitor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready<T>(reading: Reading<T>) -> T {
        match reading {
            Reading::Ready { value } => value,
            Reading::Failed { reason } => panic!("{reason}"),
        }
    }

    #[test]
    fn this_computer_is_described_plausibly() {
        let mut monitor = HardwareMonitor::new();
        monitor.read();
        std::thread::sleep(Duration::from_millis(200));
        let report = monitor.read();

        let cpu = ready(report.cpu);
        assert!(cpu.cores >= 1 && cpu.threads >= cpu.cores, "{cpu:?}");
        let usage = cpu.usage_percent.unwrap();
        assert!((0.0..=100.0).contains(&usage), "{usage}");

        let memory = ready(report.memory);
        assert!(memory.available_bytes < memory.total_bytes, "{memory:?}");

        for gpu in ready(report.gpus) {
            assert!(!gpu.name.is_empty());
            assert!(
                gpu.usage_percent.is_none_or(|u| (0.0..=100.0).contains(&u)),
                "{gpu:?}"
            );
        }
        let system = std::env::var("SystemDrive").unwrap();
        let volume = report.volumes.iter().find(|v| v.mount == system).unwrap();
        assert!(volume.free_bytes < volume.total_bytes, "{volume:?}");
        assert!(report.uptime_seconds > 0);
    }

    #[test]
    fn filler_texts_count_as_missing() {
        assert!(is_filler("To Be Filled By O.E.M."));
        assert!(is_filler("Default string"));
        assert!(!is_filler("B760M"));
    }
}
