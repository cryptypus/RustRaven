//! Reading registry keys and waiting for them to change. Nothing here writes.

use std::time::Duration;

use windows::{
    Wdk::System::Registry::{KeyNameInformation, NtQueryKey},
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_KEY_DELETED, ERROR_MORE_DATA,
            ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, HANDLE, WIN32_ERROR,
        },
        System::Registry::{
            HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_CONFIG, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
            HKEY_USERS, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_NOTIFY_CHANGE_LAST_SET,
            REG_NOTIFY_CHANGE_NAME, REG_NOTIFY_THREAD_AGNOSTIC, RegCloseKey, RegEnumKeyExW,
            RegEnumValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
        },
    },
    core::{HSTRING, PWSTR},
};

use crate::{PlatformError, wait, windows_impl::OwnedHandle};

/// Limits that Windows documents, including the terminating null.
const KEY_NAME_UNITS: usize = 256;
const VALUE_NAME_UNITS: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hive {
    LocalMachine,
    CurrentUser,
    Users,
    ClassesRoot,
    CurrentConfig,
}

impl Hive {
    fn key(self) -> HKEY {
        match self {
            Self::LocalMachine => HKEY_LOCAL_MACHINE,
            Self::CurrentUser => HKEY_CURRENT_USER,
            Self::Users => HKEY_USERS,
            Self::ClassesRoot => HKEY_CLASSES_ROOT,
            Self::CurrentConfig => HKEY_CURRENT_CONFIG,
        }
    }
}

/// Windows keeps separate copies of some keys for 32-bit programs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegistryView {
    Bits64,
    Bits32,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    #[error("the key does not exist")]
    Missing,
    #[error("access to the key was denied")]
    AccessDenied,
    #[error(transparent)]
    Failed(#[from] PlatformError),
}

fn check(operation: &'static str, status: WIN32_ERROR) -> Result<(), RegistryError> {
    match status {
        ERROR_SUCCESS => Ok(()),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_KEY_DELETED => {
            Err(RegistryError::Missing)
        }
        ERROR_ACCESS_DENIED => Err(RegistryError::AccessDenied),
        other => Err(PlatformError {
            operation,
            message: other.to_hresult().message(),
        }
        .into()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawValue {
    /// Empty for the key's default value.
    pub name: String,
    /// The `REG_*` number.
    pub kind: u32,
    pub size: usize,
    /// `None` when the value is larger than the caller accepts.
    pub data: Option<Vec<u8>>,
}

/// A key opened for reading.
pub struct RegistryKey(HKEY);

impl Drop for RegistryKey {
    fn drop(&mut self) {
        // SAFETY: the key was opened by `open` and is closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl RegistryKey {
    /// `path` must not contain a null character, because Windows would open another key.
    pub fn open(hive: Hive, path: &str, view: RegistryView) -> Result<Self, RegistryError> {
        if path.contains('\0') {
            return Err(PlatformError {
                operation: "Opening the key",
                message: "its name contains a null character, which Windows programs cannot open"
                    .to_owned(),
            }
            .into());
        }
        let view = match view {
            RegistryView::Bits64 => KEY_WOW64_64KEY,
            RegistryView::Bits32 => KEY_WOW64_32KEY,
        };
        let mut key = HKEY::default();
        // SAFETY: the path is a valid string and `key` is writable.
        let status = unsafe {
            RegOpenKeyExW(
                hive.key(),
                &HSTRING::from(path),
                None,
                KEY_READ | view,
                &mut key,
            )
        };
        check("RegOpenKeyExW", status)?;
        Ok(Self(key))
    }

    /// The name the kernel uses, such as `\REGISTRY\MACHINE\SOFTWARE\WOW6432Node`, after
    /// links and the 32-bit view are resolved.
    pub fn kernel_name(&self) -> Result<String, RegistryError> {
        // The structure is a length in bytes followed by the name.
        let mut buffer = vec![0u32; 16 * 1024];
        let mut returned = 0u32;
        // SAFETY: an open key is a valid handle, and `buffer` is writable for the size given.
        let status = unsafe {
            NtQueryKey(
                HANDLE(self.0.0),
                KeyNameInformation,
                Some(buffer.as_mut_ptr().cast()),
                size_of_val(buffer.as_slice()) as u32,
                &mut returned,
            )
        };
        status.ok().map_err(|error| PlatformError {
            operation: "NtQueryKey",
            message: error.message(),
        })?;
        let units: Vec<u16> = buffer[1..]
            .iter()
            .flat_map(|word| [*word as u16, (word >> 16) as u16])
            .take(buffer[0] as usize / 2)
            .collect();
        Ok(String::from_utf16_lossy(&units))
    }

    /// Names of at most `limit` subkeys, and whether there are more.
    pub fn subkeys(&self, limit: usize) -> Result<(Vec<String>, bool), RegistryError> {
        let mut names = Vec::new();
        let mut buffer = [0u16; KEY_NAME_UNITS];
        for index in 0.. {
            let mut length = buffer.len() as u32;
            // SAFETY: the key is open, and `length` holds the capacity of `buffer`.
            let status = unsafe {
                RegEnumKeyExW(
                    self.0,
                    index,
                    Some(PWSTR(buffer.as_mut_ptr())),
                    &mut length,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            check("RegEnumKeyExW", status)?;
            if names.len() == limit {
                return Ok((names, true));
            }
            names.push(String::from_utf16_lossy(&buffer[..length as usize]));
        }
        Ok((names, false))
    }

    /// At most `limit` values, and whether there are more. Data longer than `max_bytes` is
    /// left out.
    pub fn values(
        &self,
        limit: usize,
        max_bytes: usize,
    ) -> Result<(Vec<RawValue>, bool), RegistryError> {
        let mut values = Vec::new();
        let mut name = vec![0u16; VALUE_NAME_UNITS];
        for index in 0.. {
            let Some(value) = self.value(index, max_bytes, &mut name)? else {
                break;
            };
            if values.len() == limit {
                return Ok((values, true));
            }
            values.push(value);
        }
        Ok((values, false))
    }

    fn value(
        &self,
        index: u32,
        max_bytes: usize,
        name: &mut [u16],
    ) -> Result<Option<RawValue>, RegistryError> {
        let mut data: Option<Vec<u8>> = None;
        loop {
            let mut name_length = name.len() as u32;
            let mut kind = 0u32;
            let mut size = data.as_ref().map_or(0, Vec::len) as u32;
            // SAFETY: the key is open, and both lengths hold the capacity of their buffers.
            // Without a data buffer only the size is reported.
            let status = unsafe {
                RegEnumValueW(
                    self.0,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut name_length,
                    None,
                    Some(&mut kind),
                    data.as_mut().map(|data| data.as_mut_ptr()),
                    Some(&mut size),
                )
            };
            match status {
                ERROR_NO_MORE_ITEMS => return Ok(None),
                // The value grew after its size was read, so start again.
                ERROR_MORE_DATA => {
                    data = None;
                    continue;
                }
                other => check("RegEnumValueW", other)?,
            }
            let size = size as usize;
            let value = |data| RawValue {
                name: String::from_utf16_lossy(&name[..name_length as usize]),
                kind,
                size,
                data,
            };
            match data {
                Some(mut data) => {
                    data.truncate(size);
                    return Ok(Some(value(Some(data))));
                }
                None if size > max_bytes => return Ok(Some(value(None))),
                None if size == 0 => return Ok(Some(value(Some(Vec::new())))),
                None => data = Some(vec![0; size]),
            }
        }
    }
}

/// Signals when anything below a key changes.
pub struct RegistryWatch {
    // Closed before the event, which ends the request for notification.
    key: RegistryKey,
    event: OwnedHandle,
}

impl RegistryWatch {
    pub const CAPACITY: usize = wait::MAX_HANDLES;

    /// Starts watching. Changes from now on are signalled.
    pub fn new(key: RegistryKey) -> Result<Self, RegistryError> {
        let watch = Self {
            key,
            event: wait::event(false)?,
        };
        watch.arm()?;
        Ok(watch)
    }

    /// Windows signals once per call. Call this before reading the key again, so that no
    /// change is missed. Fails with [`RegistryError::Missing`] when the key was deleted.
    pub fn arm(&self) -> Result<(), RegistryError> {
        // SAFETY: the key and the event are open. Windows keeps its own reference to the
        // event for as long as the request lasts.
        let status = unsafe {
            RegNotifyChangeKeyValue(
                self.key.0,
                true,
                REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_THREAD_AGNOSTIC,
                Some(self.event.0),
                true,
            )
        };
        check("RegNotifyChangeKeyValue", status)
    }

    /// Indexes of the watches that were signalled, or none when the time ran out.
    /// `watches` must not be empty or longer than [`Self::CAPACITY`].
    pub fn wait(watches: &[&Self], timeout: Duration) -> Result<Vec<usize>, PlatformError> {
        let events: Vec<_> = watches.iter().map(|watch| watch.event.0).collect();
        let mut signalled = Vec::new();
        let mut timeout = timeout;
        // Waiting resets an event, so each one is returned at most once.
        while let Some(index) = wait::any(&events, timeout)? {
            signalled.push(index);
            timeout = Duration::ZERO;
        }
        signalled.sort_unstable();
        Ok(signalled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";

    #[test]
    fn values_match_the_documented_reader() {
        let key = RegistryKey::open(
            Hive::LocalMachine,
            crate::registry::CURRENT_VERSION,
            RegistryView::Bits64,
        )
        .unwrap();
        let (values, more) = key.values(1000, 1 << 20).unwrap();
        assert!(!more);
        let release = values.iter().find(|v| v.name == "CurrentBuild").unwrap();
        let units: Vec<u16> = release.data.as_ref().unwrap()[..release.size]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        let text = String::from_utf16(&units).unwrap();
        assert_eq!(
            Some(text.trim_end_matches('\0').to_owned()),
            crate::registry::string(crate::registry::CURRENT_VERSION, "CurrentBuild")
        );
        assert!(key.subkeys(5).unwrap().1, "there are more than five");
        let (small, _) = key.values(1000, 1).unwrap();
        assert!(small.iter().any(|v| v.data.is_none() && v.size > 1));
    }

    #[test]
    fn the_32_bit_view_names_its_own_key() {
        let name = |view| {
            let key = RegistryKey::open(Hive::LocalMachine, RUN, view).unwrap();
            key.kernel_name().unwrap().to_lowercase()
        };
        assert_eq!(
            name(RegistryView::Bits64),
            format!(r"\REGISTRY\MACHINE\{RUN}").to_lowercase()
        );
        assert!(name(RegistryView::Bits32).contains(r"\wow6432node\"));
    }

    #[test]
    fn missing_and_forbidden_keys_are_told_apart() {
        let open = |path| RegistryKey::open(Hive::LocalMachine, path, RegistryView::Bits64).err();
        assert_eq!(
            open(r"SOFTWARE\RustRaven\None"),
            Some(RegistryError::Missing)
        );
        if !crate::is_elevated().unwrap() {
            assert_eq!(open(r"SAM\SAM"), Some(RegistryError::AccessDenied));
        }
        assert!(matches!(open("SOFT\0WARE"), Some(RegistryError::Failed(_))));
    }

    #[test]
    fn an_unchanged_key_is_not_signalled() {
        let key = RegistryKey::open(Hive::LocalMachine, RUN, RegistryView::Bits64).unwrap();
        let watch = RegistryWatch::new(key).unwrap();
        let signalled = RegistryWatch::wait(&[&watch], Duration::from_millis(50)).unwrap();
        assert!(signalled.is_empty());
    }
}
