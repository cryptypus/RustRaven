//! Turns the kernel's file names into the paths that people and other programs use.

use std::time::{Duration, Instant};

use windows::{
    Win32::{
        Storage::FileSystem::{GetLogicalDrives, QueryDosDeviceW},
        System::SystemInformation::GetSystemWindowsDirectoryW,
    },
    core::HSTRING,
};

/// A drive that appears later, such as a USB stick, is found at the next check.
const CHECK_AGAIN: Duration = Duration::from_secs(5);

pub(crate) struct Paths {
    /// Device and drive, such as `\Device\HarddiskVolume3` and `C:`.
    drives: Vec<(String, String)>,
    /// Such as `C:\Windows`.
    windows: String,
    checked: Instant,
}

impl Paths {
    pub(crate) fn new() -> Self {
        Self {
            drives: drives(),
            windows: windows_folder(),
            checked: Instant::now(),
        }
    }

    #[cfg(test)]
    pub(crate) fn fixed(drives: &[(&str, &str)], windows: &str) -> Self {
        let owned = |(device, drive): &(&str, &str)| (device.to_string(), drive.to_string());
        Self {
            drives: drives.iter().map(owned).collect(),
            windows: windows.to_owned(),
            checked: Instant::now(),
        }
    }

    /// The path with a drive letter, or the name unchanged if there is none for it.
    pub(crate) fn resolve(&mut self, name: &str) -> String {
        if let Some(path) = self.known(name) {
            return path;
        }
        if self.checked.elapsed() >= CHECK_AGAIN {
            self.drives = drives();
            self.checked = Instant::now();
            if let Some(path) = self.known(name) {
                return path;
            }
        }
        name.to_owned()
    }

    fn known(&self, name: &str) -> Option<String> {
        if let Some(path) = name.strip_prefix(r"\??\") {
            return Some(path.to_owned());
        }
        if let Some(rest) = under(name, r"\SystemRoot") {
            return Some(format!("{}{rest}", self.windows));
        }
        if let Some(rest) = under(name, r"\Device\Mup") {
            return Some(format!(r"\{rest}"));
        }
        self.drives
            .iter()
            .find_map(|(device, drive)| Some(format!("{drive}{}", under(name, device)?)))
    }

    /// Whether a resolved path is in the Windows folder.
    pub(crate) fn is_windows(&self, path: &str) -> bool {
        under(path, &self.windows).is_some()
    }
}

/// The part after `folder`, starting with a backslash, ignoring case.
fn under<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let (start, rest) = path.split_at_checked(folder.len())?;
    (rest.starts_with('\\') && start.eq_ignore_ascii_case(folder)).then_some(rest)
}

pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

fn drives() -> Vec<(String, String)> {
    // SAFETY: takes no arguments and only returns a number.
    let present = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| present & (1 << bit) != 0)
        .filter_map(|(_, letter)| {
            let drive = format!("{letter}:");
            let mut buffer = [0u16; 1024];
            // SAFETY: the name outlives the call and the buffer's length goes with it.
            let length = unsafe { QueryDosDeviceW(&HSTRING::from(&drive), Some(&mut buffer)) };
            // Several names can follow each other; the first is the current one.
            let device = buffer[..(length as usize).min(buffer.len())]
                .split(|unit| *unit == 0)
                .next()?;
            (!device.is_empty()).then(|| (String::from_utf16_lossy(device), drive))
        })
        .collect()
}

fn windows_folder() -> String {
    let mut buffer = [0u16; 1024];
    // SAFETY: the buffer is writable and its length goes with it.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut buffer)) } as usize;
    match buffer.get(..length) {
        Some(path) if length > 0 => String::from_utf16_lossy(path),
        _ => r"C:\Windows".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> Paths {
        let drives = [
            (r"\Device\HarddiskVolume3", "C:"),
            (r"\Device\HarddiskVolume31", "D:"),
        ];
        Paths::fixed(&drives, r"C:\Windows")
    }

    #[test]
    fn kernel_names_become_paths() {
        let mut paths = paths();
        for (name, path) in [
            (r"\Device\HarddiskVolume3\a\b.exe", r"C:\a\b.exe"),
            (r"\device\harddiskvolume31\b.exe", r"D:\b.exe"),
            (
                r"\SystemRoot\System32\ntdll.dll",
                r"C:\Windows\System32\ntdll.dll",
            ),
            (r"\??\E:\x.exe", r"E:\x.exe"),
            (r"\Device\Mup\server\share\x.exe", r"\\server\share\x.exe"),
            // No drive has this volume.
            (
                r"\Device\HarddiskVolume9\x.exe",
                r"\Device\HarddiskVolume9\x.exe",
            ),
            ("", ""),
        ] {
            assert_eq!(paths.resolve(name), path);
        }
    }

    #[test]
    fn only_the_windows_folder_itself_counts() {
        let paths = paths();
        assert!(paths.is_windows(r"c:\windows\system32\x.dll"));
        assert!(!paths.is_windows(r"C:\WindowsOld\x.dll"));
        assert!(!paths.is_windows(r"C:\ü"));
    }

    #[test]
    fn the_system_drive_of_this_computer_is_found() {
        let paths = Paths::new();
        let (drive, _) = paths.windows.split_once('\\').unwrap();
        assert!(paths.drives.iter().any(|(_, d)| d == drive));
    }
}
