//! NVIDIA's management library, which the graphics driver installs. It is loaded at run
//! time, because most computers do not have it.

use std::{
    ffi::{CStr, c_char, c_int, c_uint, c_void},
    ptr,
};

use windows::{
    Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    core::{PCSTR, s, w},
};

type Device = *mut c_void;
type Status = c_int;
const SUCCESS: Status = 0;
const TEMPERATURE_GPU: c_int = 0;

/// `nvmlPciInfo_t` as used by `nvmlDeviceGetPciInfo_v3`.
#[repr(C)]
struct PciInfo {
    legacy_bus_id: [c_char; 16],
    domain: c_uint,
    bus: c_uint,
    device: c_uint,
    /// Device ID in the upper half and vendor ID in the lower half.
    pci_device_id: c_uint,
    subsystem_id: c_uint,
    bus_id: [c_char; 32],
}

pub(super) struct Nvml {
    get_count: unsafe extern "C" fn(*mut c_uint) -> Status,
    get_handle: unsafe extern "C" fn(c_uint, *mut Device) -> Status,
    get_pci: unsafe extern "C" fn(Device, *mut PciInfo) -> Status,
    get_temperature: Option<unsafe extern "C" fn(Device, c_int, *mut c_uint) -> Status>,
    get_cores: Option<unsafe extern "C" fn(Device, *mut c_uint) -> Status>,
    get_driver: Option<unsafe extern "C" fn(*mut c_char, c_uint) -> Status>,
}

pub(super) struct NvidiaDevice {
    pub(super) temperature: Option<u32>,
    pub(super) cuda_cores: Option<u32>,
    pub(super) driver_version: Option<String>,
}

impl Nvml {
    /// `None` when no NVIDIA driver is installed or its library cannot start.
    pub(super) fn load() -> Option<Self> {
        // Only the system folder is searched, so a planted copy elsewhere is not loaded.
        // The library stays loaded for the life of the process, as the pointers below need.
        // SAFETY: the name is a valid constant string.
        let library =
            unsafe { LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok()?;
        // SAFETY: the library is loaded and the names are valid constant strings.
        let find = |name: PCSTR| unsafe { GetProcAddress(library, name) };

        #[allow(
            clippy::missing_transmute_annotations,
            reason = "the fields name the types"
        )]
        // SAFETY: each signature is the one NVIDIA documents for that function name. The
        // `_v2` and `_v3` names fix the version of the structures they use.
        let nvml = unsafe {
            use std::mem::transmute;
            let start: unsafe extern "C" fn() -> Status = transmute(find(s!("nvmlInit_v2"))?);
            if start() != SUCCESS {
                return None;
            }
            Self {
                get_count: transmute(find(s!("nvmlDeviceGetCount_v2"))?),
                get_handle: transmute(find(s!("nvmlDeviceGetHandleByIndex_v2"))?),
                get_pci: transmute(find(s!("nvmlDeviceGetPciInfo_v3"))?),
                get_temperature: transmute(find(s!("nvmlDeviceGetTemperature"))),
                get_cores: transmute(find(s!("nvmlDeviceGetNumGpuCores"))),
                get_driver: transmute(find(s!("nvmlSystemGetDriverVersion"))),
            }
        };
        Some(nvml)
    }

    /// The first card with this PCI ID. Identical cards share it, so with two of the same
    /// model both show the first one's temperature.
    pub(super) fn device(&self, pci_device_id: u32) -> Option<NvidiaDevice> {
        let mut count = 0;
        // SAFETY: the library is started and `count` is writable.
        if unsafe { (self.get_count)(&mut count) } != SUCCESS {
            return None;
        }
        let device = (0..count).find_map(|index| {
            let mut device: Device = ptr::null_mut();
            // SAFETY: all-zero is valid for this plain data structure.
            let mut pci: PciInfo = unsafe { std::mem::zeroed() };
            // SAFETY: both outputs are writable; the handle is used only if it was set.
            let found = unsafe {
                (self.get_handle)(index, &mut device) == SUCCESS
                    && (self.get_pci)(device, &mut pci) == SUCCESS
            };
            (found && pci.pci_device_id == pci_device_id).then_some(device)
        })?;

        let mut value = 0;
        // SAFETY: `device` is a valid handle and `value` is writable.
        let temperature = self.get_temperature.and_then(|get| unsafe {
            (get(device, TEMPERATURE_GPU, &mut value) == SUCCESS).then_some(value)
        });
        // SAFETY: as above.
        let cuda_cores = self
            .get_cores
            .and_then(|get| unsafe { (get(device, &mut value) == SUCCESS).then_some(value) });
        Some(NvidiaDevice {
            temperature,
            cuda_cores,
            driver_version: self.driver_version(),
        })
    }

    fn driver_version(&self) -> Option<String> {
        let get = self.get_driver?;
        let mut text: [c_char; 80] = [0; 80];
        // SAFETY: the buffer is writable and its length is passed with it.
        if unsafe { get(text.as_mut_ptr(), text.len() as c_uint) } != SUCCESS {
            return None;
        }
        // SAFETY: on success the text is null-terminated within the buffer.
        let text = unsafe { CStr::from_ptr(text.as_ptr()) };
        Some(text.to_string_lossy().into_owned())
    }
}
