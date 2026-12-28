//! Read-only file inspection. Nothing here runs, loads or changes a file.

mod analysis;
mod blocks;
mod collector;
mod executable;
mod findings;
mod pe;

use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf, Prefix},
};

use rustraven_core::Timestamp;
use rustraven_platform::VersionInfo;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

pub use analysis::{FileAnalysis, Finding, analyze, signature};
pub use collector::FileCollector;
pub use executable::ExecutableInfo;
pub use pe::{ExecutableAnalysis, ImportedLibrary, Section};
pub use rustraven_platform::Signature;

const HASH_BUFFER: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("{0} is not a complete path to a file")]
    NotAPath(PathBuf),
    #[error("{0} does not exist")]
    Missing(PathBuf),
    #[error("access to {0} was denied")]
    AccessDenied(PathBuf),
    #[error("{0} is a folder")]
    Folder(PathBuf),
    #[error("could not read {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FileProperties {
    pub path: String,
    pub name: String,
    pub folder: bool,
    /// Zero for folders.
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub created_at: Option<Timestamp>,
    pub modified_at: Option<Timestamp>,
    pub read_only: bool,
    /// Present for Windows executables, whatever the file is called.
    pub executable: Option<ExecutableInfo>,
    pub version: Option<VersionInfo>,
}

pub fn properties(path: &Path) -> Result<FileProperties, FileError> {
    let path = checked(path)?;
    let metadata = fs::metadata(path).map_err(|e| error(path, e))?;
    let time = |time: io::Result<_>| time.ok().map(Timestamp::from);
    let executable = if metadata.is_file() {
        let mut file = File::open(path).map_err(|e| error(path, e))?;
        executable::inspect(&mut file).map_err(|e| error(path, e))?
    } else {
        None
    };
    Ok(FileProperties {
        path: path.display().to_string(),
        name: path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
        folder: metadata.is_dir(),
        size_bytes: if metadata.is_file() {
            metadata.len()
        } else {
            0
        },
        created_at: time(metadata.created()),
        modified_at: time(metadata.modified()),
        read_only: metadata.permissions().readonly(),
        version: executable
            .as_ref()
            .and_then(|_| rustraven_platform::version_info(path)),
        executable,
    })
}

/// SHA-256 of the content, in lower-case hexadecimal.
pub fn sha256(path: &Path) -> Result<String, FileError> {
    let path = checked(path)?;
    if path.is_dir() {
        return Err(FileError::Folder(path.to_owned()));
    }
    let mut file = File::open(path).map_err(|e| error(path, e))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; HASH_BUFFER];
    loop {
        match file.read(&mut buffer).map_err(|e| error(path, e))? {
            0 => break,
            read => hasher.update(&buffer[..read]),
        }
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The program's icon as a PNG image, or `None` when the file has none.
pub fn icon(path: &Path) -> Result<Option<Vec<u8>>, FileError> {
    checked(path).map(rustraven_platform::program_icon)
}

/// Shows the file in its folder.
pub fn reveal(path: &Path) -> Result<(), FileError> {
    let path = checked(path)?;
    fs::metadata(path).map_err(|e| error(path, e))?;
    rustraven_platform::reveal(path).map_err(|e| FileError::Read {
        path: path.to_owned(),
        source: io::Error::other(e),
    })
}

/// Accepts complete paths on drives and network shares. Device paths such as
/// `\\.\PhysicalDrive0` are refused, because reading from a device can have effects.
fn checked(path: &Path) -> Result<&Path, FileError> {
    let accepted = path.is_absolute()
        && matches!(
            path.components().next(),
            Some(Component::Prefix(prefix)) if matches!(
                prefix.kind(),
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(..) | Prefix::VerbatimUNC(..)
            )
        );
    if accepted {
        Ok(path)
    } else {
        Err(FileError::NotAPath(path.to_owned()))
    }
}

fn error(path: &Path, source: io::Error) -> FileError {
    let path = path.to_owned();
    match source.kind() {
        io::ErrorKind::NotFound => FileError::Missing(path),
        io::ErrorKind::PermissionDenied => FileError::AccessDenied(path),
        _ => FileError::Read { path, source },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_match_the_published_test_vectors() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.txt");
        fs::write(&path, "abc").unwrap();
        assert_eq!(
            sha256(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        fs::write(&path, vec![b'a'; 1_000_000]).unwrap();
        assert_eq!(
            sha256(&path).unwrap(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn this_test_is_recognised_as_an_executable() {
        let properties = properties(&std::env::current_exe().unwrap()).unwrap();
        let executable = properties.executable.unwrap();
        assert_eq!(executable.architecture, "x64");
        assert!(!executable.library);
        assert!(properties.size_bytes > 0 && properties.created_at.is_some());
    }

    #[test]
    fn other_files_and_folders_have_no_executable_details() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes.exe");
        fs::write(&path, "MZ, but only by name").unwrap();
        assert_eq!(properties(&path).unwrap().executable, None);
        assert!(properties(folder.path()).unwrap().folder);
        assert!(matches!(sha256(folder.path()), Err(FileError::Folder(_))));
    }

    #[test]
    fn unsuitable_paths_are_refused() {
        for path in [
            "notes.txt",
            r"\\.\PhysicalDrive0",
            r"\\?\GLOBALROOT\Device",
            r"C:notes.txt",
        ] {
            let result = properties(Path::new(path));
            assert!(
                matches!(result, Err(FileError::NotAPath(_))),
                "{path}: {result:?}"
            );
        }
        assert!(matches!(
            properties(Path::new(r"C:\no\such.txt")),
            Err(FileError::Missing(_))
        ));
    }
}
