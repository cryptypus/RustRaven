//! Writing to folders the user chose.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use rustraven_core::Timestamp;
use rustraven_storage::StorageError;

fn refused(path: &Path, error: &io::Error) -> StorageError {
    StorageError::Refused(format!("{}: {error}", path.display()))
}

/// Creates a folder that did not exist, so that an export never replaces a file.
pub(crate) fn new_folder(parent: &Path, name: &str) -> Result<PathBuf, StorageError> {
    if !parent.is_absolute() || !parent.is_dir() {
        let message = format!("{} is not an existing folder", parent.display());
        return Err(StorageError::Refused(message));
    }
    let name = file_name(name);
    let seconds = Timestamp::now().as_micros() / 1_000_000;
    for attempt in 0..100 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let path = parent.join(format!("{name} {seconds}{suffix}"));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(refused(&path, &error)),
        }
    }
    Err(StorageError::Exists("a folder for this export"))
}

pub(crate) fn write(folder: &Path, name: &str, content: &[u8]) -> Result<(), StorageError> {
    let path = folder.join(file_name(name));
    fs::write(&path, content).map_err(|error| refused(&path, &error))
}

/// Replaces everything that Windows does not allow in a name or gives a meaning to.
pub(crate) fn file_name(text: &str) -> String {
    let safe: String = text
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .take(80)
        .collect();
    let safe = safe.trim().trim_end_matches('.').to_owned();
    let stem = safe
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")));
    if safe.is_empty() || device {
        format!("_{safe}")
    } else {
        safe
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_leave_the_folder_or_name_a_device() {
        assert_eq!(file_name(r"..\..\a:b"), "..-..-a-b");
        assert_eq!(file_name("nul.txt"), "_nul.txt");
        assert_eq!(file_name("  "), "_");
        assert_eq!(file_name("Case 1."), "Case 1");
    }

    #[test]
    fn an_export_never_uses_an_existing_folder() {
        let parent = tempfile::tempdir().unwrap();
        let first = new_folder(parent.path(), "a").unwrap();
        let second = new_folder(parent.path(), "a").unwrap();
        assert_ne!(first, second);
        assert!(new_folder(Path::new("relative"), "a").is_err());
    }
}
