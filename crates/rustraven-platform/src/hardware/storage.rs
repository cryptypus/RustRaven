use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::{
    Win32::{
        Storage::FileSystem::{
            CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
            GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
            OPEN_EXISTING,
        },
        System::{
            IO::DeviceIoControl,
            Ioctl::{IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER},
            WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE},
        },
    },
    core::HSTRING,
};
use wmi::WMIConnection;

use crate::{PlatformError, windows_impl::OwnedHandle};

/// `FILE_DEVICE_DISK` from the Windows driver headers.
const DEVICE_TYPE_DISK: u32 = 7;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DiskInfo {
    /// Windows' number for the disk, which volumes refer to.
    pub number: Option<u32>,
    pub name: String,
    pub media: Option<MediaKind>,
    pub bus: Option<BusKind>,
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub health: Option<DiskHealth>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MediaKind {
    Hdd,
    Ssd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum BusKind {
    Nvme,
    Sata,
    Usb,
    Virtual,
}

/// Windows' own judgement, based on what the disk reports about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DiskHealth {
    Healthy,
    Warning,
    Unhealthy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VolumeInfo {
    /// Drive letter, such as `C:`.
    pub mount: String,
    pub label: Option<String>,
    pub file_system: Option<String>,
    #[ts(type = "number")]
    pub total_bytes: u64,
    #[ts(type = "number")]
    pub free_bytes: u64,
    /// `None` for virtual drives, which are not on a disk of this computer.
    pub disk_number: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename = "MSFT_PhysicalDisk", rename_all = "PascalCase")]
struct PhysicalDisk {
    device_id: Option<String>,
    friendly_name: Option<String>,
    media_type: Option<u16>,
    bus_type: Option<u16>,
    size: Option<u64>,
    health_status: Option<u16>,
}

pub(super) fn disks() -> Result<Vec<DiskInfo>, PlatformError> {
    let failed = |error: wmi::WMIError| PlatformError {
        operation: "Asking Windows for its disks",
        message: error.to_string(),
    };
    let storage = WMIConnection::with_namespace_path(r"ROOT\Microsoft\Windows\Storage");
    let disks: Vec<PhysicalDisk> = storage.map_err(failed)?.query().map_err(failed)?;
    let mut disks: Vec<_> = disks.into_iter().map(describe).collect();
    disks.sort_by_key(|disk| disk.number);
    Ok(disks)
}

/// The numbers are those documented for `MSFT_PhysicalDisk`.
fn describe(disk: PhysicalDisk) -> DiskInfo {
    DiskInfo {
        number: disk.device_id.and_then(|id| id.parse().ok()),
        name: disk
            .friendly_name
            .unwrap_or_else(|| "Unnamed disk".to_owned()),
        media: match disk.media_type {
            Some(3) => Some(MediaKind::Hdd),
            Some(4) => Some(MediaKind::Ssd),
            _ => None,
        },
        bus: match disk.bus_type {
            Some(17) => Some(BusKind::Nvme),
            Some(3 | 11) => Some(BusKind::Sata),
            Some(7) => Some(BusKind::Usb),
            Some(14 | 15) => Some(BusKind::Virtual),
            _ => None,
        },
        size_bytes: disk.size.unwrap_or_default(),
        health: match disk.health_status {
            Some(0) => Some(DiskHealth::Healthy),
            Some(1) => Some(DiskHealth::Warning),
            Some(2) => Some(DiskHealth::Unhealthy),
            _ => None,
        },
    }
}

/// Volumes on local disks. Network drives are left out, because asking one that is not
/// reachable can block for a long time.
pub(super) fn volumes() -> Vec<VolumeInfo> {
    // SAFETY: the call takes nothing.
    let drives = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|index| drives & (1 << index) != 0)
        .filter_map(|index| volume(char::from(b'A' + index)))
        .collect()
}

/// `None` for other kinds of drive, and for empty card readers.
fn volume(letter: char) -> Option<VolumeInfo> {
    let root = HSTRING::from(format!(r"{letter}:\"));
    // SAFETY: `root` is a valid string that outlives the call.
    let kind = unsafe { GetDriveTypeW(&root) };
    if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
        return None;
    }
    let (mut total, mut free) = (0u64, 0u64);
    // SAFETY: as above, and both outputs are writable.
    unsafe { GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)) }.ok()?;
    let mut label = [0u16; 64];
    let mut file_system = [0u16; 64];
    // SAFETY: as above; the buffers carry their own length.
    let named = unsafe {
        GetVolumeInformationW(
            &root,
            Some(&mut label),
            None,
            None,
            None,
            Some(&mut file_system),
        )
    };
    let text = |buffer: &[u16]| {
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        let text = String::from_utf16_lossy(&buffer[..end]);
        (named.is_ok() && !text.is_empty()).then_some(text)
    };
    Some(VolumeInfo {
        mount: format!("{letter}:"),
        label: text(&label),
        file_system: text(&file_system),
        total_bytes: total,
        free_bytes: free,
        disk_number: disk_number(letter),
    })
}

fn disk_number(letter: char) -> Option<u32> {
    let device = HSTRING::from(format!(r"\\.\{letter}:"));
    // No access rights are requested, which is enough to ask for the number and works
    // without administrator rights.
    // SAFETY: `device` is a valid string that outlives the call.
    let handle = unsafe {
        CreateFileW(
            &device,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .ok()?;
    let handle = OwnedHandle(handle);
    let mut number = STORAGE_DEVICE_NUMBER::default();
    let mut returned = 0u32;
    // SAFETY: the output is writable and its exact size is passed with it.
    unsafe {
        DeviceIoControl(
            handle.0,
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            None,
            0,
            Some((&raw mut number).cast()),
            size_of::<STORAGE_DEVICE_NUMBER>() as u32,
            Some(&mut returned),
            None,
        )
    }
    .ok()?;
    // Virtual drives, such as those of cloud storage, answer with another kind of device.
    (number.DeviceType == DEVICE_TYPE_DISK).then_some(number.DeviceNumber)
}
