//! What a process is and what started it, for one process at a time.

use std::path::Path;

use rustraven_core::ProcessKey;
use windows::{
    Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation},
    Win32::System::Threading::PROCESS_BASIC_INFORMATION,
};

use crate::{
    ImagePath,
    process_details::created,
    processes::{image_path_of, list, open},
    refusal::Refusal,
    windows_impl::OwnedHandle,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOrigin {
    pub key: ProcessKey,
    pub name: String,
    pub path: ImagePath,
    /// PID of the creator, or zero. It may since have been reused.
    pub parent_pid: u32,
}

/// `None` when no such process runs. Reads only this process, unless Windows refuses to
/// open it. The list of all processes then says everything but the path.
pub fn process_origin(pid: u32) -> Option<ProcessOrigin> {
    match open(pid) {
        Ok(process) => opened(pid, &process).or_else(|| listed(pid)),
        Err(Refusal::AccessDenied) => listed(pid),
        Err(Refusal::Other(_)) => None,
    }
}

fn opened(pid: u32, process: &OwnedHandle) -> Option<ProcessOrigin> {
    let path = image_path_of(process);
    let ImagePath::Known { path: file } = &path else {
        return None;
    };
    Some(ProcessOrigin {
        key: ProcessKey {
            pid,
            created_filetime: Some(created(process)?),
        },
        name: Path::new(file).file_name()?.to_string_lossy().into_owned(),
        path,
        parent_pid: parent_pid(process)?,
    })
}

fn parent_pid(process: &OwnedHandle) -> Option<u32> {
    let mut information = PROCESS_BASIC_INFORMATION::default();
    let mut returned = 0u32;
    // SAFETY: `process` is an open handle, and the buffer is the structure that belongs to
    // this class, with its exact size.
    let status = unsafe {
        NtQueryInformationProcess(
            process.0,
            ProcessBasicInformation,
            (&raw mut information).cast(),
            size_of::<PROCESS_BASIC_INFORMATION>() as u32,
            &mut returned,
        )
    };
    status.is_ok().then_some(())?;
    u32::try_from(information.InheritedFromUniqueProcessId).ok()
}

fn listed(pid: u32) -> Option<ProcessOrigin> {
    let process = list().ok()?.into_iter().find(|p| p.pid == pid)?;
    Some(ProcessOrigin {
        key: ProcessKey {
            pid,
            created_filetime: process.created_filetime,
        },
        name: process.name,
        path: ImagePath::AccessDenied,
        parent_pid: process.parent_pid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_process_is_described_like_in_the_list() {
        let all = crate::processes().unwrap();
        let id = std::process::id();
        let denied = all.iter().find(|p| p.path == ImagePath::AccessDenied);
        let this = all.iter().find(|p| p.pid == id);
        for listed in this.into_iter().chain(denied) {
            let origin = process_origin(listed.pid).unwrap();
            assert_eq!(origin.key.created_filetime, listed.created_filetime);
            assert_eq!(
                (&origin.name, &origin.path, origin.parent_pid),
                (&listed.name, &listed.path, listed.parent_pid)
            );
        }
        // PIDs are multiples of four, so this one never exists.
        assert_eq!(process_origin(3), None);
    }
}
