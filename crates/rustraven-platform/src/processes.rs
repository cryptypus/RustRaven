use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
};

use windows::{
    Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS},
    Win32::{
        Foundation::{STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING},
        System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
    },
    core::PWSTR,
};

use crate::{
    ImagePath, PlatformError, RawProcess,
    refusal::Refusal,
    windows_impl::{OwnedHandle, failed},
};

const SYSTEM_PROCESS_INFORMATION: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(5);
const IDLE_PID: u32 = 0;
const SYSTEM_PID: u32 = 4;

/// Start of `SYSTEM_PROCESS_INFORMATION`. Windows reports it for every process without
/// needing access to the process, which no documented alternative does for creation
/// times. The SDK marks some of these fields as reserved, so
/// `creation_times_match_the_documented_api` checks the layout against `GetProcessTimes`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Entry {
    next_entry_offset: u32,
    threads: u32,
    private_working_set: i64,
    hard_faults: u32,
    peak_threads: u32,
    cycles: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UNICODE_STRING,
    base_priority: i32,
    pid: usize,
    parent_pid: usize,
    handles: u32,
    session_id: u32,
}

/// Lists every process. Fields that need access to a process say so individually.
pub fn processes() -> Result<Vec<RawProcess>, PlatformError> {
    ProcessReader::default().read()
}

/// Lists processes repeatedly without opening each one again.
#[derive(Default)]
pub struct ProcessReader {
    /// By PID and creation time, which together are never reused.
    paths: HashMap<(u32, u64), ImagePath>,
}

impl ProcessReader {
    pub fn read(&mut self) -> Result<Vec<RawProcess>, PlatformError> {
        let mut processes = list()?;
        let mut running = HashSet::with_capacity(processes.len());
        for process in &mut processes {
            let Some(created) = process.created_filetime else {
                process.path = image_path(process.pid);
                continue;
            };
            let key = (process.pid, created);
            running.insert(key);
            process.path = match self.paths.get(&key) {
                // An unexpected error may not happen again, so it is not kept.
                Some(path) if !matches!(path, ImagePath::Unknown { .. }) => path.clone(),
                _ => {
                    let path = image_path(process.pid);
                    self.paths.insert(key, path.clone());
                    path
                }
            };
        }
        self.paths.retain(|key, _| running.contains(key));
        Ok(processes)
    }
}

/// Paths are left for the reader to fill in.
pub(crate) fn list() -> Result<Vec<RawProcess>, PlatformError> {
    let buffer = query()?;
    let bytes = size_of_val(buffer.as_slice());
    let base = buffer.as_ptr().cast::<u8>();
    let mut processes = Vec::with_capacity(512);
    let mut offset = 0usize;
    while offset + size_of::<Entry>() <= bytes {
        // SAFETY: the loop condition keeps the whole entry inside `buffer`, and
        // `read_unaligned` needs no alignment. Every bit pattern is valid for `Entry`.
        let entry = unsafe { base.add(offset).cast::<Entry>().read_unaligned() };
        processes.push(describe(&entry, base, bytes));
        if entry.next_entry_offset == 0 {
            break;
        }
        offset += entry.next_entry_offset as usize;
    }
    Ok(processes)
}

fn query() -> Result<Vec<u64>, PlatformError> {
    // Elements are u64 so that the buffer has the alignment Windows expects.
    let mut buffer = vec![0u64; 64 * 1024];
    loop {
        let size = size_of_val(buffer.as_slice()) as u32;
        let mut needed = 0u32;
        // SAFETY: `buffer` is writable for `size` bytes and `needed` is writable.
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESS_INFORMATION,
                buffer.as_mut_ptr().cast::<c_void>(),
                size,
                &mut needed,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            // Processes can start between the two calls, so leave room for more.
            buffer.resize((needed.max(size) as usize / 8) * 5 / 4, 0);
            continue;
        }
        status.ok().map_err(failed("NtQuerySystemInformation"))?;
        return Ok(buffer);
    }
}

fn describe(entry: &Entry, base: *const u8, bytes: usize) -> RawProcess {
    let pid = entry.pid as u32;
    let name = image_name(&entry.image_name, base, bytes);
    RawProcess {
        pid,
        parent_pid: entry.parent_pid as u32,
        created_filetime: u64::try_from(entry.create_time).ok().filter(|t| *t != 0),
        name: name.unwrap_or_else(|| match pid {
            IDLE_PID => "System Idle Process".to_owned(),
            _ => format!("Unnamed process {pid}"),
        }),
        path: ImagePath::None,
        session_id: entry.session_id,
        threads: entry.threads,
        memory_bytes: entry.private_working_set.max(0).cast_unsigned(),
        cpu_time: entry
            .user_time
            .saturating_add(entry.kernel_time)
            .max(0)
            .cast_unsigned(),
    }
}

fn image_name(name: &UNICODE_STRING, base: *const u8, bytes: usize) -> Option<String> {
    let length = usize::from(name.Length);
    let start = (name.Buffer.0 as usize).checked_sub(base as usize)?;
    if length == 0 || start.checked_add(length)? > bytes {
        return None;
    }
    // SAFETY: the check above keeps the text inside the buffer. Windows aligns it to
    // two bytes, as every UNICODE_STRING requires.
    let text = unsafe { std::slice::from_raw_parts(name.Buffer.0, length / 2) };
    Some(String::from_utf16_lossy(text))
}

/// Asks only for the right that Windows grants most widely, which cannot read memory.
pub(crate) fn open(pid: u32) -> Result<OwnedHandle, Refusal> {
    // SAFETY: opening by PID has no memory requirements; failure is returned.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }?;
    Ok(OwnedHandle(handle))
}

fn image_path(pid: u32) -> ImagePath {
    if pid == IDLE_PID || pid == SYSTEM_PID {
        return ImagePath::None;
    }
    match open(pid) {
        Ok(process) => image_path_of(&process),
        Err(Refusal::AccessDenied) => ImagePath::AccessDenied,
        Err(Refusal::Other(reason)) => ImagePath::Unknown { reason },
    }
}

pub(crate) fn image_path_of(process: &OwnedHandle) -> ImagePath {
    // The longest path Windows supports.
    let mut buffer = vec![0u16; 32_768];
    let mut length = buffer.len() as u32;
    // SAFETY: `length` holds the capacity of `buffer` in UTF-16 units.
    let result = unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    };
    match result {
        Ok(()) => ImagePath::Known {
            path: String::from_utf16_lossy(&buffer[..length as usize]),
        },
        Err(error) => ImagePath::Unknown {
            reason: error.message(),
        },
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };

    use super::*;

    fn this_process() -> RawProcess {
        let id = std::process::id();
        processes()
            .unwrap()
            .into_iter()
            .find(|p| p.pid == id)
            .unwrap()
    }

    #[test]
    fn creation_times_match_the_documented_api() {
        let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: the pseudo-handle is always valid and all four outputs are writable.
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        }
        .unwrap();
        let expected = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
        assert_eq!(this_process().created_filetime, Some(expected));
    }

    #[test]
    fn this_process_is_described_correctly() {
        let this = this_process();
        let path = std::env::current_exe().unwrap();
        assert_eq!(path.file_name().unwrap().to_str(), Some(this.name.as_str()));
        assert_eq!(
            this.path,
            ImagePath::Known {
                path: path.display().to_string()
            }
        );
        assert!(this.threads > 0);
        assert!(this.memory_bytes > 0);
    }

    #[test]
    fn processor_time_matches_the_documented_api() {
        // Work until the time is well above zero.
        let started = std::time::Instant::now();
        while started.elapsed() < std::time::Duration::from_millis(100) {
            std::hint::black_box(started);
        }
        let documented = || {
            let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
            // SAFETY: as above.
            unsafe {
                GetProcessTimes(
                    GetCurrentProcess(),
                    &mut created,
                    &mut exit,
                    &mut kernel,
                    &mut user,
                )
            }
            .unwrap();
            [kernel, user]
                .map(|t| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime))
                .iter()
                .sum::<u64>()
        };
        let before = documented();
        let reported = this_process().cpu_time;
        assert!(before > 0 && (before..=documented()).contains(&reported));
    }

    #[test]
    fn a_reader_gives_the_same_paths_on_every_read() {
        let mut reader = ProcessReader::default();
        let id = std::process::id();
        let mut path = || {
            let all = reader.read().unwrap();
            all.into_iter().find(|p| p.pid == id).unwrap().path
        };
        let first = path();
        assert!(matches!(first, ImagePath::Known { .. }));
        assert_eq!(first, path());
    }

    #[test]
    fn system_processes_are_listed_even_without_access() {
        let all = processes().unwrap();
        let system = all.iter().find(|p| p.pid == SYSTEM_PID).unwrap();
        assert_eq!(system.name, "System");
        assert!(all.iter().any(|p| p.name.eq_ignore_ascii_case("csrss.exe")));
    }
}
