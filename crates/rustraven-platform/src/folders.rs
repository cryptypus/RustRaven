//! Changes to files in watched folders.

use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    time::Duration,
};

use windows::Win32::{
    Foundation::{ERROR_IO_INCOMPLETE, ERROR_NOTIFY_ENUM_DIR, HANDLE},
    Storage::FileSystem::{
        FILE_ACTION, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED, FILE_ACTION_REMOVED,
        FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, ReadDirectoryChangesW,
    },
    System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
};

use crate::{PlatformError, wait, windows_impl::OwnedHandle};

/// Network shares do not support more than 64 KB.
const BUFFER_WORDS: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderEvent {
    Changed {
        path: PathBuf,
        change: FolderChange,
    },
    /// More changed at once than Windows could hold. It does not say what or how much.
    Overflow {
        folder: PathBuf,
    },
    /// The folder can no longer be watched, for example because it was deleted.
    Ended {
        folder: PathBuf,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderChange {
    Created,
    Modified,
    Deleted,
    Renamed { from: PathBuf },
}

/// Watches folders including their subfolders. Dropping it ends every watch.
#[derive(Default)]
pub struct FolderWatcher {
    folders: Vec<Folder>,
}

impl FolderWatcher {
    pub const CAPACITY: usize = wait::MAX_HANDLES;

    pub fn add(&mut self, path: &Path) -> io::Result<()> {
        if self.folders.len() == Self::CAPACITY {
            return Err(io::Error::other(format!(
                "Windows can watch at most {} folders at once",
                Self::CAPACITY
            )));
        }
        let mut folder = Folder::open(path)?;
        folder.start().map_err(io::Error::other)?;
        self.folders.push(folder);
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.folders.is_empty()
    }

    /// Returns what changed, or nothing when the time ran out. Needs a watched folder.
    pub fn wait(&mut self, timeout: Duration) -> Result<Vec<FolderEvent>, PlatformError> {
        let events: Vec<_> = self.folders.iter().map(|f| f.event.0).collect();
        let mut changes = Vec::new();
        if wait::any(&events, timeout)?.is_some() {
            // Every folder is checked, so that a busy one cannot hold back the others.
            self.folders.retain_mut(|folder| {
                let ended = folder.collect(&mut changes);
                if let Err(reason) = &ended {
                    changes.push(FolderEvent::Ended {
                        folder: folder.path.clone(),
                        reason: reason.clone(),
                    });
                }
                ended.is_ok()
            });
        }
        Ok(changes)
    }
}

/// Memory that Windows writes to while a read is in progress.
struct Operation {
    overlapped: OVERLAPPED,
    buffer: [u32; BUFFER_WORDS],
}

struct Folder {
    path: PathBuf,
    handle: File,
    event: OwnedHandle,
    /// Owned, and freed on drop. It is a pointer because Windows also holds one.
    operation: *mut Operation,
    reading: bool,
    /// Old name of a rename whose new name has not arrived yet.
    renamed_from: Option<PathBuf>,
}

impl Folder {
    fn open(path: &Path) -> io::Result<Self> {
        let handle = OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY.0)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED).0)
            .open(path)?;
        if !handle.metadata()?.is_dir() {
            return Err(io::Error::from(io::ErrorKind::NotADirectory));
        }
        let event = wait::event(true).map_err(io::Error::other)?;
        let operation = Box::new(Operation {
            overlapped: OVERLAPPED {
                hEvent: event.0,
                ..Default::default()
            },
            buffer: [0; BUFFER_WORDS],
        });
        Ok(Self {
            path: path.to_owned(),
            handle,
            event,
            operation: Box::into_raw(operation),
            reading: false,
            renamed_from: None,
        })
    }

    fn raw_handle(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }

    fn start(&mut self) -> Result<(), String> {
        // SAFETY: `operation` stays allocated until drop, which first waits for the read to
        // end. No read is in progress, and the buffer is aligned to four and has the given
        // size.
        let result = unsafe {
            ReadDirectoryChangesW(
                self.raw_handle(),
                (&raw mut (*self.operation).buffer).cast(),
                size_of::<[u32; BUFFER_WORDS]>() as u32,
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_LAST_WRITE
                    | FILE_NOTIFY_CHANGE_SIZE,
                None,
                Some(&raw mut (*self.operation).overlapped),
                None,
            )
        };
        self.reading = result.is_ok();
        result.map_err(|error| error.message())
    }

    /// Adds what a finished read found and starts the next one. Windows keeps changes that
    /// happen in between.
    fn collect(&mut self, changes: &mut Vec<FolderEvent>) -> Result<(), String> {
        let mut bytes = 0u32;
        // SAFETY: a read was started with this handle and operation, and `bytes` is writable.
        let result = unsafe {
            GetOverlappedResult(
                self.raw_handle(),
                &raw const (*self.operation).overlapped,
                &mut bytes,
                false,
            )
        };
        let overflow = match result {
            Ok(()) => bytes == 0,
            Err(error) if error.code() == ERROR_IO_INCOMPLETE.to_hresult() => return Ok(()),
            Err(error) if error.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() => true,
            Err(error) => {
                self.reading = false;
                return Err(error.message());
            }
        };
        self.reading = false;
        if overflow {
            changes.push(FolderEvent::Overflow {
                folder: self.path.clone(),
            });
        } else {
            // SAFETY: the read has ended, so only this thread uses the buffer until `start`.
            let buffer = unsafe { &(*self.operation).buffer };
            let used = (bytes as usize).div_ceil(4).min(BUFFER_WORDS);
            let records = records(&buffer[..used]);
            self.interpret(records, changes);
        }
        self.start()
    }

    fn interpret(&mut self, records: Vec<(FILE_ACTION, String)>, changes: &mut Vec<FolderEvent>) {
        for (action, name) in records {
            let path = self.path.join(name);
            let change = match action {
                FILE_ACTION_ADDED => FolderChange::Created,
                FILE_ACTION_REMOVED => FolderChange::Deleted,
                FILE_ACTION_MODIFIED => FolderChange::Modified,
                FILE_ACTION_RENAMED_OLD_NAME => {
                    self.renamed_from = Some(path);
                    continue;
                }
                FILE_ACTION_RENAMED_NEW_NAME => match self.renamed_from.take() {
                    Some(from) => FolderChange::Renamed { from },
                    // The old name was lost, and the file is new under this one.
                    None => FolderChange::Created,
                },
                _ => continue,
            };
            changes.push(FolderEvent::Changed { path, change });
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let mut bytes = 0u32;
        // SAFETY: Windows may write to `operation` until the read has ended, so this waits
        // for that before freeing it. Cancelling makes the wait short, and fails only if the
        // read has already ended. `operation` came from `Box::into_raw` and is freed once.
        unsafe {
            if self.reading {
                let overlapped = &raw const (*self.operation).overlapped;
                let _ = CancelIoEx(self.raw_handle(), Some(overlapped));
                let _ = GetOverlappedResult(self.raw_handle(), overlapped, &mut bytes, true);
            }
            drop(Box::from_raw(self.operation));
        }
    }
}

/// Splits a buffer of `FILE_NOTIFY_INFORMATION`: offset of the next record, action, length
/// of the name in bytes, and the name.
fn records(buffer: &[u32]) -> Vec<(FILE_ACTION, String)> {
    let mut records = Vec::new();
    let mut rest = buffer;
    while let [next, action, length, name @ ..] = rest {
        let units: Vec<u16> = name
            .iter()
            .flat_map(|word| [*word as u16, (word >> 16) as u16])
            .take(*length as usize / 2)
            .collect();
        records.push((FILE_ACTION(*action), String::from_utf16_lossy(&units)));
        match rest.get(*next as usize / 4..) {
            Some(following) if *next != 0 => rest = following,
            _ => break,
        }
    }
    records
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_split_and_damage_is_harmless() {
        let name = |a: char, b: char| u32::from(a as u16) | u32::from(b as u16) << 16;
        let buffer = [16, 1, 4, name('a', 'b'), 0, 3, 2, name('c', '\0')];
        assert_eq!(
            records(&buffer),
            [
                (FILE_ACTION_ADDED, "ab".to_owned()),
                (FILE_ACTION_MODIFIED, "c".to_owned())
            ]
        );
        assert_eq!(records(&[u32::MAX, 1, u32::MAX]).len(), 1);
        assert!(records(&[]).is_empty());
    }

    #[test]
    fn missing_folders_and_files_are_refused() {
        let mut watcher = FolderWatcher::default();
        let missing = watcher.add(Path::new(r"C:\no\such\folder")).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        let file = std::env::current_exe().unwrap();
        let file = watcher.add(&file).unwrap_err();
        assert_eq!(file.kind(), io::ErrorKind::NotADirectory);
        assert!(watcher.is_empty());
    }
}
