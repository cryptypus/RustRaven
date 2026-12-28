//! File details that only Windows can provide.

use std::{ffi::c_void, path::Path, ptr};

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::{
    Win32::{
        Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::Shell::{Common::ITEMIDLIST, ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName},
    },
    core::HSTRING,
};

use crate::{PlatformError, windows_impl::failed};

/// What the publisher wrote into the file. Anyone can write anything here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VersionInfo {
    pub description: Option<String>,
    pub company: Option<String>,
    pub product: Option<String>,
    pub file_version: Option<String>,
    pub original_name: Option<String>,
}

/// `None` when the file has no version information.
pub fn version_info(path: &Path) -> Option<VersionInfo> {
    let path = HSTRING::from(path);
    // SAFETY: `path` is a valid string that outlives the call.
    let bytes = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if bytes == 0 {
        return None;
    }
    let mut block = vec![0u64; (bytes as usize).div_ceil(8)];
    // SAFETY: `block` is writable for `bytes` bytes.
    unsafe { GetFileVersionInfoW(&path, None, bytes, block.as_mut_ptr().cast()) }.ok()?;

    let translations = query(&block, r"\VarFileInfo\Translation")?;
    // Each entry is a language and a code page. The first one is the file's main language.
    let (language, code_page) = match translations {
        [a, b, ..] => (*a, *b),
        _ => return None,
    };
    let text = |name: &str| {
        let value = query(
            &block,
            &format!(r"\StringFileInfo\{language:04x}{code_page:04x}\{name}"),
        )?;
        let text = String::from_utf16_lossy(value);
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    Some(VersionInfo {
        description: text("FileDescription"),
        company: text("CompanyName"),
        product: text("ProductName"),
        file_version: text("FileVersion"),
        original_name: text("OriginalFilename"),
    })
}

/// Finds a value in version information, as UTF-16 units.
fn query<'a>(block: &'a [u64], name: &str) -> Option<&'a [u16]> {
    let mut value: *mut c_void = ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: `block` holds complete version information and both outputs are writable.
    let found = unsafe {
        VerQueryValueW(
            block.as_ptr().cast(),
            &HSTRING::from(name),
            &mut value,
            &mut length,
        )
    };
    if !found.as_bool() || value.is_null() || length == 0 {
        return None;
    }
    // The length counts bytes for the binary translation list, but characters for text.
    let units = if name.ends_with("Translation") {
        length / 2
    } else {
        length
    } as usize;
    let start = (value as usize).checked_sub(block.as_ptr() as usize)?;
    if start + units * 2 > size_of_val(block) || start % 2 != 0 {
        return None;
    }
    // SAFETY: the check above keeps the value inside `block`, which the result borrows.
    Some(unsafe { std::slice::from_raw_parts(value.cast::<u16>(), units) })
}

struct Com;

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: created only after a successful CoInitializeEx on this thread.
        unsafe { CoUninitialize() };
    }
}

struct Item(*mut ITEMIDLIST);

impl Drop for Item {
    fn drop(&mut self) {
        // SAFETY: the list was allocated by SHParseDisplayName and is freed once.
        unsafe { ILFree(Some(self.0)) };
    }
}

/// Opens the containing folder with the file selected, in Explorer or whichever program the
/// user has chosen for folders. Must not be called on a thread that already uses COM
/// differently, such as the window's.
pub fn reveal(path: &Path) -> Result<(), PlatformError> {
    // SAFETY: balanced by `Com` when it succeeds.
    let started = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = started.is_ok().then_some(Com);

    let mut item = ptr::null_mut();
    // SAFETY: the name is a valid string and `item` is writable.
    unsafe { SHParseDisplayName(&HSTRING::from(path), None, &mut item, 0, None) }
        .map_err(failed("Finding the file"))?;
    let item = Item(item);
    // With no further items, the given item itself is selected in its folder.
    // SAFETY: `item` is a valid list.
    unsafe { SHOpenFolderAndSelectItems(item.0, None, 0) }.map_err(failed("Opening the folder"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_file_names_its_publisher() {
        let windows = std::env::var("SystemRoot").unwrap();
        let info = version_info(&Path::new(&windows).join("explorer.exe")).unwrap();
        assert_eq!(info.company.as_deref(), Some("Microsoft Corporation"));
        assert!(info.file_version.is_some());
    }

    #[test]
    fn files_without_version_information_have_none() {
        assert_eq!(version_info(Path::new(file!())), None);
        assert_eq!(version_info(Path::new(r"C:\no\such\file.exe")), None);
    }

    #[test]
    fn revealing_a_missing_file_fails() {
        assert!(reveal(Path::new(r"C:\no\such\file.exe")).is_err());
    }
}
