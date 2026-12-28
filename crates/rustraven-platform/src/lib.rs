//! Windows version, privilege and capability detection.
//!
//! This is the only crate that calls Win32 directly.

mod certificates;
mod console;
mod dns;
mod files;
mod folders;
mod hardware;
mod icons;
mod network;
mod packets;
mod process_details;
mod process_origin;
mod processes;
mod proxy_settings;
mod refusal;
mod registry;
mod registry_keys;
mod relaunch;
mod services;
mod signature;
mod token;
mod wait;
mod windows_impl;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{operation} failed: {message}")]
pub struct PlatformError {
    pub operation: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HostInfo {
    pub computer_name: String,
    /// Marketing name, such as "Windows 11 Pro".
    pub os_name: String,
    /// Feature release, such as "25H2". Absent when Windows does not report one.
    pub os_release: Option<String>,
    /// Full build, such as "10.0.26100.4061".
    pub os_build: String,
    pub architecture: String,
    pub logical_processors: u32,
}

/// Whether RustRaven can use a Windows feature with its current rights.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
#[ts(export)]
pub enum Availability {
    Available,
    AccessDenied {
        requirement: String,
    },
    /// The check itself failed, so the real state is not known.
    Unknown {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Capability {
    pub name: String,
    pub availability: Availability,
}

/// One process as Windows reports it, before relationships are resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawProcess {
    pub pid: u32,
    /// PID of the creator. It may since have been reused.
    pub parent_pid: u32,
    pub created_filetime: Option<u64>,
    pub name: String,
    pub path: ImagePath,
    pub session_id: u32,
    pub threads: u32,
    pub memory_bytes: u64,
    /// Processor time used since the process started, in units of 100 ns.
    pub cpu_time: u64,
}

/// A value that Windows may refuse to give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum Detail<T> {
    Known { value: T },
    AccessDenied,
    Unknown { reason: String },
}

impl<T> Detail<T> {
    pub fn known(&self) -> Option<&T> {
        match self {
            Self::Known { value } => Some(value),
            Self::AccessDenied | Self::Unknown { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum ImagePath {
    Known {
        path: String,
    },
    /// The process has no executable file.
    None,
    AccessDenied,
    Unknown {
        reason: String,
    },
}

pub use certificates::{
    distrust_certificate, is_certificate_trusted, protect, trust_certificate, unprotect,
};
pub use console::{local_time, prepare_console};
pub use dns::{DnsCacheEntry, dns_cache};
pub use files::{VersionInfo, reveal, version_info};
pub use folders::{FolderChange, FolderEvent, FolderWatcher};
pub use hardware::{
    BoardInfo, BusKind, CpuInfo, DiskHealth, DiskInfo, GpuInfo, GpuVendor, HardwareMonitor,
    HardwareReport, MediaKind, MemoryInfo, Reading, VolumeInfo,
};
pub use icons::program_icon;
pub use network::{
    AdapterKind, Connection, Endpoint, NetworkAdapter, Protocol, TcpState, connections,
};
pub use packets::{CaptureEvent, CaptureSource, CapturedPacket, PacketCapture, capture_sources};
pub use process_details::{ProcessDetails, process_details};
pub use process_origin::{ProcessOrigin, process_origin};
pub use processes::{ProcessReader, processes};
pub use proxy_settings::{ProxySettings, proxy_settings, set_proxy_settings};
pub use registry_keys::{Hive, RawValue, RegistryError, RegistryKey, RegistryView, RegistryWatch};
pub use relaunch::{relaunch, wait_for_previous_instance};
pub use services::{ServiceInfo, ServiceKind, ServiceState, StartType, services};
pub use signature::{Signature, signature};
pub use token::{Account, IntegrityLevel};
pub use windows_impl::{capabilities, host_info, is_elevated, logical_processors};

#[cfg(not(windows))]
compile_error!("RustRaven only supports Windows");
