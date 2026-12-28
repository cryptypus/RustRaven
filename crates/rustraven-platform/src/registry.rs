//! Read-only access to values under `HKEY_LOCAL_MACHINE`.

use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
    },
    core::HSTRING,
};

pub(crate) const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
pub(crate) const BIOS: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
pub(crate) const FIRST_PROCESSOR: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

/// `None` when the value is missing, empty or not text.
pub(crate) fn string(key: &str, name: &str) -> Option<String> {
    let mut buffer = [0u16; 256];
    let mut bytes = size_of_val(&buffer) as u32;
    // SAFETY: `bytes` holds the size of `buffer`, and RRF_RT_REG_SZ guarantees the
    // returned value is a null-terminated string that fits.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let units = (bytes as usize / size_of::<u16>()).min(buffer.len());
    let text = String::from_utf16_lossy(&buffer[..units]);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_owned())
}

pub(crate) fn dword(key: &str, name: &str) -> Option<u32> {
    let mut value = 0u32;
    let mut bytes = size_of::<u32>() as u32;
    // SAFETY: `value` is four writable bytes, matching both `bytes` and RRF_RT_REG_DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut bytes),
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}
