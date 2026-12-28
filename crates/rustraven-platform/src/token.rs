//! What a process's access token says about its user and rights.

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, PoisonError},
};

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::{
    Win32::{
        Foundation::{HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::ConvertSidToStringSidW, GetSidSubAuthority, GetSidSubAuthorityCount,
            GetTokenInformation, LookupAccountSidW, PSID, SID_AND_ATTRIBUTES, SID_NAME_USE,
            TOKEN_ELEVATION, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TokenElevation,
            TokenIntegrityLevel, TokenUser,
        },
        System::Threading::OpenProcessToken,
    },
    core::PWSTR,
};

use crate::{refusal::Refusal, windows_impl::OwnedHandle};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Account {
    /// `DOMAIN\name`. `None` when Windows knows no name for the identifier.
    pub name: Option<String>,
    /// Security identifier, such as `S-1-5-18`.
    pub sid: String,
}

/// How much Windows trusts a process. A process cannot change one with a higher level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum IntegrityLevel {
    Untrusted,
    Low,
    Medium,
    High,
    System,
    Protected,
}

/// Each value starts a range that lasts until the next one.
fn integrity_level(rid: u32) -> IntegrityLevel {
    match rid {
        0..0x1000 => IntegrityLevel::Untrusted,
        0x1000..0x2000 => IntegrityLevel::Low,
        0x2000..0x3000 => IntegrityLevel::Medium,
        0x3000..0x4000 => IntegrityLevel::High,
        0x4000..0x5000 => IntegrityLevel::System,
        _ => IntegrityLevel::Protected,
    }
}

pub(crate) struct Token(OwnedHandle);

impl Token {
    pub(crate) fn of(process: &OwnedHandle) -> Result<Self, Refusal> {
        let mut token = HANDLE::default();
        // SAFETY: `process` is an open handle and `token` is writable.
        unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) }?;
        Ok(Self(OwnedHandle(token)))
    }

    pub(crate) fn account(&self) -> Result<Account, Refusal> {
        let buffer = self.read(TokenUser)?;
        account(sid_in(&buffer)?)
    }

    pub(crate) fn integrity(&self) -> Result<IntegrityLevel, Refusal> {
        let buffer = self.read(TokenIntegrityLevel)?;
        let sid = sid_in(&buffer)?;
        // SAFETY: `sid` is a valid SID inside `buffer`. An integrity SID has at least one
        // part, which the check confirms, and both pointers lead into the SID.
        let rid = unsafe {
            match *GetSidSubAuthorityCount(sid) {
                0 => None,
                count => Some(*GetSidSubAuthority(sid, u32::from(count) - 1)),
            }
        };
        rid.map(integrity_level)
            .ok_or_else(|| Refusal::Other("Windows reported no integrity level".to_owned()))
    }

    pub(crate) fn elevated(&self) -> Result<bool, Refusal> {
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned = 0u32;
        // SAFETY: the buffer is a TOKEN_ELEVATION and its exact size is passed with it.
        unsafe {
            GetTokenInformation(
                self.0.0,
                TokenElevation,
                Some((&raw mut elevation).cast()),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut returned,
            )
        }?;
        Ok(elevation.TokenIsElevated != 0)
    }

    fn read(&self, class: TOKEN_INFORMATION_CLASS) -> Result<Vec<u64>, Refusal> {
        let mut bytes = 0u32;
        // SAFETY: without a buffer the call only reports the size needed. It then fails by
        // design; a real failure shows again in the call below.
        let _ = unsafe { GetTokenInformation(self.0.0, class, None, 0, &mut bytes) };
        let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
        // SAFETY: `buffer` is writable for `bytes` bytes and aligned to eight.
        unsafe {
            GetTokenInformation(
                self.0.0,
                class,
                Some(buffer.as_mut_ptr().cast()),
                bytes,
                &mut bytes,
            )
        }?;
        Ok(buffer)
    }
}

/// `TOKEN_USER` and `TOKEN_MANDATORY_LABEL` both consist of one `SID_AND_ATTRIBUTES`,
/// whose SID follows in the same buffer.
fn sid_in(buffer: &[u64]) -> Result<PSID, Refusal> {
    if size_of_val(buffer) < size_of::<SID_AND_ATTRIBUTES>() {
        return Err(Refusal::Other("Windows reported no identifier".to_owned()));
    }
    // SAFETY: the check above keeps the structure inside `buffer`, which is aligned for it.
    Ok(unsafe { (*buffer.as_ptr().cast::<SID_AND_ATTRIBUTES>()).Sid })
}

/// Names by SID. For accounts of a domain, Windows may ask the domain controller.
static NAMES: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);

fn account(sid: PSID) -> Result<Account, Refusal> {
    let text = sid_text(sid)?;
    let known = {
        let names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
        names.get(&text).cloned()
    };
    let name = known.or_else(|| {
        let name = account_name(sid)?;
        let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
        names.insert(text.clone(), name.clone());
        Some(name)
    });
    Ok(Account { name, sid: text })
}

fn sid_text(sid: PSID) -> Result<String, Refusal> {
    let mut text = PWSTR::null();
    // SAFETY: `sid` is a valid SID and `text` is writable.
    unsafe { ConvertSidToStringSidW(sid, &mut text) }?;
    // SAFETY: the call succeeded, so `text` is a null-terminated string.
    let result = unsafe { text.to_string() };
    // SAFETY: the string was allocated for us by the call above and is freed once.
    unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    result.map_err(|error| Refusal::Other(error.to_string()))
}

fn account_name(sid: PSID) -> Option<String> {
    // Account names have at most 256 characters and domain names 255.
    let mut name = [0u16; 257];
    let mut domain = [0u16; 257];
    let mut name_length = name.len() as u32;
    let mut domain_length = domain.len() as u32;
    let mut kind = SID_NAME_USE::default();
    // SAFETY: `sid` is a valid SID, and both lengths hold the capacity of their buffers.
    unsafe {
        LookupAccountSidW(
            None,
            sid,
            Some(PWSTR(name.as_mut_ptr())),
            &mut name_length,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_length,
            &mut kind,
        )
    }
    .ok()?;
    let name = String::from_utf16_lossy(name.get(..name_length as usize)?);
    let domain = String::from_utf16_lossy(domain.get(..domain_length as usize)?);
    Some(if domain.is_empty() {
        name
    } else {
        format!(r"{domain}\{name}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integrity_levels_cover_their_ranges() {
        assert_eq!(integrity_level(0), IntegrityLevel::Untrusted);
        assert_eq!(integrity_level(0x2000), IntegrityLevel::Medium);
        // "Medium plus" is still below high.
        assert_eq!(integrity_level(0x2100), IntegrityLevel::Medium);
        assert_eq!(integrity_level(0x3000), IntegrityLevel::High);
        assert_eq!(integrity_level(0x5000), IntegrityLevel::Protected);
    }
}
