//! What Windows tells about one process when asked. Nothing here reads its memory.

use rustraven_core::ProcessKey;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::{
    Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation},
    Win32::{
        Foundation::{
            APPMODEL_ERROR_NO_PACKAGE, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, FILETIME,
            STATUS_ACCESS_DENIED, UNICODE_STRING,
        },
        Storage::Packaging::Appx::GetPackageFullName,
        System::{
            SystemInformation::{
                IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64,
                IMAGE_FILE_MACHINE_ARMNT, IMAGE_FILE_MACHINE_I386, IMAGE_FILE_MACHINE_UNKNOWN,
            },
            Threading::{GetProcessTimes, IsWow64Process2},
        },
    },
    core::PWSTR,
};

use crate::{
    Account, Detail, IntegrityLevel, processes::open, refusal::Refusal, token::Token,
    windows_impl::OwnedHandle,
};

/// A command line has at most 32,767 characters, stored after a `UNICODE_STRING`.
const COMMAND_LINE_BYTES: usize = size_of::<UNICODE_STRING>() + 2 * 32_768;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProcessDetails {
    /// Read from the same handle as the rest, so a caller can tell whether the PID was
    /// reused. Without access the creation time is `None`.
    pub key: ProcessKey,
    /// As the program was started. A program can change its own afterwards.
    pub command_line: Detail<String>,
    pub user: Detail<Account>,
    pub architecture: Detail<String>,
    pub integrity: Detail<IntegrityLevel>,
    /// Runs with full administrator rights.
    pub elevated: Detail<bool>,
    /// Full name of the app package, or `None` for ordinary programs.
    pub package: Detail<Option<String>>,
}

pub fn process_details(pid: u32) -> ProcessDetails {
    let process = match open(pid) {
        Ok(process) => process,
        Err(refusal) => return refused(pid, &refusal),
    };
    let (user, integrity, elevated) = match Token::of(&process) {
        Ok(token) => (
            token.account().into(),
            token.integrity().into(),
            token.elevated().into(),
        ),
        Err(refusal) => (same(&refusal), same(&refusal), same(&refusal)),
    };
    ProcessDetails {
        key: ProcessKey {
            pid,
            created_filetime: created(&process),
        },
        command_line: command_line(&process).into(),
        user,
        architecture: architecture(&process).into(),
        integrity,
        elevated,
        package: package(&process).into(),
    }
}

fn refused(pid: u32, refusal: &Refusal) -> ProcessDetails {
    ProcessDetails {
        key: ProcessKey {
            pid,
            created_filetime: None,
        },
        command_line: same(refusal),
        user: same(refusal),
        architecture: same(refusal),
        integrity: same(refusal),
        elevated: same(refusal),
        package: same(refusal),
    }
}

fn same<T>(refusal: &Refusal) -> Detail<T> {
    match refusal {
        Refusal::AccessDenied => Detail::AccessDenied,
        Refusal::Other(reason) => Detail::Unknown {
            reason: reason.clone(),
        },
    }
}

pub(crate) fn created(process: &OwnedHandle) -> Option<u64> {
    let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: `process` is an open handle and all four outputs are writable.
    unsafe { GetProcessTimes(process.0, &mut created, &mut exit, &mut kernel, &mut user) }.ok()?;
    Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

fn command_line(process: &OwnedHandle) -> Result<String, Refusal> {
    // Elements are u64 so that the buffer is aligned for UNICODE_STRING.
    let mut buffer = vec![0u64; COMMAND_LINE_BYTES.div_ceil(8)];
    let bytes = size_of_val(buffer.as_slice());
    let mut returned = 0u32;
    // SAFETY: `process` is an open handle, and `buffer` is writable for `bytes` bytes.
    let status = unsafe {
        NtQueryInformationProcess(
            process.0,
            ProcessCommandLineInformation,
            buffer.as_mut_ptr().cast(),
            bytes as u32,
            &mut returned,
        )
    };
    if status == STATUS_ACCESS_DENIED {
        return Err(Refusal::AccessDenied);
    }
    status.ok()?;
    let base = buffer.as_ptr().cast::<u8>();
    // SAFETY: the buffer is larger than a UNICODE_STRING, aligned for it, and was filled in
    // with one by the successful call.
    let text = unsafe { base.cast::<UNICODE_STRING>().read() };
    let length = usize::from(text.Length);
    if length == 0 {
        return Ok(String::new());
    }
    let start = (text.Buffer.0 as usize).checked_sub(base as usize);
    if !start.is_some_and(|start| start % 2 == 0 && start + length <= bytes) {
        return Err(Refusal::Other(
            "Windows returned a damaged command line".to_owned(),
        ));
    }
    // SAFETY: the check above keeps the text inside `buffer` and aligned to two bytes.
    let units = unsafe { std::slice::from_raw_parts(text.Buffer.0, length / 2) };
    Ok(String::from_utf16_lossy(units))
}

fn architecture(process: &OwnedHandle) -> Result<String, Refusal> {
    let mut machine = IMAGE_FILE_MACHINE::default();
    let mut native = IMAGE_FILE_MACHINE::default();
    // SAFETY: `process` is an open handle and both outputs are writable.
    unsafe { IsWow64Process2(process.0, &mut machine, Some(&mut native)) }?;
    Ok(architecture_name(machine, native))
}

fn architecture_name(machine: IMAGE_FILE_MACHINE, native: IMAGE_FILE_MACHINE) -> String {
    match (machine, native) {
        // Windows does not report emulated x64 programs as such through this call.
        (IMAGE_FILE_MACHINE_UNKNOWN, IMAGE_FILE_MACHINE_ARM64) => "ARM64 or emulated x64",
        (IMAGE_FILE_MACHINE_UNKNOWN, IMAGE_FILE_MACHINE_AMD64) | (IMAGE_FILE_MACHINE_AMD64, _) => {
            "x64"
        }
        (IMAGE_FILE_MACHINE_UNKNOWN, IMAGE_FILE_MACHINE_I386) | (IMAGE_FILE_MACHINE_I386, _) => {
            "x86"
        }
        (IMAGE_FILE_MACHINE_ARM64, _) => "ARM64",
        (IMAGE_FILE_MACHINE_ARMNT, _) => "ARM",
        (other, _) => return format!("unrecognised (0x{:04X})", other.0),
    }
    .to_owned()
}

fn package(process: &OwnedHandle) -> Result<Option<String>, Refusal> {
    let mut length = 0u32;
    // SAFETY: `process` is an open handle; without a buffer only the length is written.
    let status = unsafe { GetPackageFullName(process.0, &mut length, None) };
    match status {
        APPMODEL_ERROR_NO_PACKAGE => return Ok(None),
        ERROR_INSUFFICIENT_BUFFER => {}
        other => return Err(windows::core::Error::from(other.to_hresult()).into()),
    }
    let mut name = vec![0u16; length as usize];
    // SAFETY: `length` is the capacity of `name`.
    let status =
        unsafe { GetPackageFullName(process.0, &mut length, Some(PWSTR(name.as_mut_ptr()))) };
    if status != ERROR_SUCCESS {
        return Err(windows::core::Error::from(status.to_hresult()).into());
    }
    let name = String::from_utf16_lossy(&name);
    Ok(Some(name.trim_end_matches('\0').to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_described_completely() {
        let details = process_details(std::process::id());
        assert!(details.key.created_filetime.is_some());
        let command_line = details.command_line.known().unwrap();
        for argument in std::env::args() {
            assert!(command_line.contains(&argument), "{command_line}");
        }
        let user = details.user.known().unwrap();
        assert!(user.sid.starts_with("S-1-5-21-") || user.sid == "S-1-5-18");
        let name = std::env::var("USERNAME").unwrap().to_lowercase();
        let shown = user.name.as_ref().unwrap().to_lowercase();
        assert!(
            shown.ends_with(&format!(r"\{name}")),
            "not the current user"
        );
        assert_eq!(details.architecture.known().unwrap(), "x64");
        assert_eq!(
            details.elevated.known(),
            Some(&crate::is_elevated().unwrap())
        );
        assert!(details.integrity.known().unwrap() >= &IntegrityLevel::Medium);
        assert_eq!(details.package, Detail::Known { value: None });
    }

    #[test]
    fn values_that_cannot_be_read_say_why() {
        // PIDs are multiples of four, so this one never exists.
        let missing = process_details(3);
        assert!(matches!(missing.command_line, Detail::Unknown { reason } if !reason.is_empty()));
        assert_eq!(missing.key.created_filetime, None);
        if !crate::is_elevated().unwrap() {
            assert_eq!(process_details(4).user, Detail::AccessDenied);
        }
    }
}
