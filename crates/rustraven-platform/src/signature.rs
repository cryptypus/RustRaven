//! Checks the publisher's signature of a file, without using the network.

use std::{fs::File, os::windows::io::AsRawHandle, path::Path, ptr};

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::{
    Win32::{
        Foundation::{
            CERT_E_CHAINING, CERT_E_EXPIRED, CERT_E_REVOKED, CERT_E_UNTRUSTEDROOT, FILETIME,
            GetLastError, HANDLE, HWND, TRUST_E_BAD_DIGEST, TRUST_E_EXPLICIT_DISTRUST,
            TRUST_E_NOSIGNATURE, TRUST_E_PROVIDER_UNKNOWN, TRUST_E_SUBJECT_FORM_UNKNOWN,
            TRUST_E_SUBJECT_NOT_TRUSTED,
        },
        Security::{
            Cryptography::{
                CERT_CONTEXT, CERT_NAME_ISSUER_FLAG, CERT_NAME_SIMPLE_DISPLAY_TYPE,
                Catalog::{
                    CATALOG_INFO, CryptCATAdminAcquireContext2,
                    CryptCATAdminCalcHashFromFileHandle2, CryptCATAdminEnumCatalogFromHash,
                    CryptCATAdminReleaseCatalogContext, CryptCATAdminReleaseContext,
                    CryptCATCatalogInfoFromContext,
                },
                CertGetNameStringW,
            },
            WinTrust::{
                WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_CATALOG_INFO, WINTRUST_DATA,
                WINTRUST_DATA_0, WINTRUST_DATA_UNION_CHOICE, WINTRUST_FILE_INFO,
                WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_CATALOG, WTD_CHOICE_FILE,
                WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
                WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain,
                WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
            },
        },
    },
    core::{HRESULT, HSTRING, PCWSTR, w},
};

/// Whether Windows can confirm who published a file and that it is unchanged since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum Signature {
    Valid {
        signer: String,
        issuer: String,
        /// When a timestamping service saw the signature, in microseconds since 1970.
        #[ts(type = "number | null")]
        signed_at: Option<rustraven_core::Timestamp>,
        /// The signature is in a catalog of Windows and not in the file itself.
        catalog: bool,
    },
    Unsigned,
    /// There is a signature, and it is wrong.
    Invalid {
        reason: String,
    },
    /// Nothing can be said, for example because a certificate is not on this computer.
    Unknown {
        reason: String,
    },
}

/// Certificates that were revoked recently are not noticed, because asking for that needs
/// the network.
pub fn signature(path: &Path) -> Signature {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) => {
            return Signature::Unknown {
                reason: format!("The file could not be opened: {error}"),
            };
        }
    };
    let name = HSTRING::from(path);
    let handle = HANDLE(file.as_raw_handle());
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(name.as_ptr()),
        hFile: handle,
        pgKnownSubject: ptr::null_mut(),
    };
    let choice = WINTRUST_DATA_0 { pFile: &mut info };
    // SAFETY: `info` matches the choice, and it, the name and the file outlive the call.
    match unsafe { verify(WTD_CHOICE_FILE, choice, false) } {
        Signature::Unsigned => in_catalogs(handle, &name),
        other => other,
    }
}

/// # Safety
/// `subject` must hold a valid pointer to the structure that `choice` names.
unsafe fn verify(
    choice: WINTRUST_DATA_UNION_CHOICE,
    subject: WINTRUST_DATA_0,
    catalog: bool,
) -> Signature {
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: choice,
        Anonymous: subject,
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    // SAFETY: `data` is complete and its subject is valid, as the caller guarantees.
    let status =
        HRESULT(unsafe { WinVerifyTrust(HWND::default(), &mut action, (&raw mut data).cast()) });
    // SAFETY: the call takes nothing. It is made before anything can replace the error.
    let detail = unsafe { GetLastError() }.to_hresult();
    let signature = if status.is_ok() {
        // SAFETY: the state of a successful check stays valid until it is closed below.
        unsafe { signer(data.hWVTStateData, catalog) }
    } else {
        failure(status, detail)
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: this frees the state of the call above, which nothing uses any more.
    unsafe { WinVerifyTrust(HWND::default(), &mut action, (&raw mut data).cast()) };
    signature
}

fn failure(status: HRESULT, detail: HRESULT) -> Signature {
    let invalid = |reason: &str| Signature::Invalid {
        reason: reason.to_owned(),
    };
    let unknown = |reason: String| Signature::Unknown { reason };
    match status {
        // Windows also uses this code when it could not look, and then sets another error.
        TRUST_E_NOSIGNATURE => match detail {
            TRUST_E_NOSIGNATURE | TRUST_E_SUBJECT_FORM_UNKNOWN | TRUST_E_PROVIDER_UNKNOWN => {
                Signature::Unsigned
            }
            other if other.is_ok() => Signature::Unsigned,
            other => unknown(format!(
                "The signature could not be read: {}",
                other.message()
            )),
        },
        // The file is of a type that cannot contain a signature.
        TRUST_E_SUBJECT_FORM_UNKNOWN | TRUST_E_PROVIDER_UNKNOWN => Signature::Unsigned,
        TRUST_E_BAD_DIGEST => invalid("The file was changed after it was signed"),
        CERT_E_EXPIRED => invalid(
            "The certificate has expired, and no timestamp shows that the file was signed before",
        ),
        CERT_E_REVOKED => invalid("The certificate was revoked"),
        TRUST_E_EXPLICIT_DISTRUST | TRUST_E_SUBJECT_NOT_TRUSTED => {
            invalid("This computer is set up not to trust the publisher")
        }
        CERT_E_UNTRUSTEDROOT => unknown(
            "The certificate leads to an authority that this computer does not trust. \
             RustRaven does not download missing authorities."
                .to_owned(),
        ),
        CERT_E_CHAINING => unknown(
            "A certificate needed for the check is not on this computer. \
             RustRaven does not download it."
                .to_owned(),
        ),
        other => unknown(other.message()),
    }
}

/// # Safety
/// `state` must be the state of a successful check that has not been closed.
unsafe fn signer(state: HANDLE, catalog: bool) -> Signature {
    let missing = || Signature::Unknown {
        reason: "The signature is valid, but Windows did not say whose it is".to_owned(),
    };
    // SAFETY: guaranteed by the caller. Each call returns null or a pointer into the state,
    // which is checked before it is used.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return missing();
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
        if signer.is_null() {
            return missing();
        }
        let Some(certificate) = WTHelperGetProvCertFromChain(signer, 0).as_ref() else {
            return missing();
        };
        let (Some(name), Some(issuer)) = (
            certificate_name(certificate.pCert, 0),
            certificate_name(certificate.pCert, CERT_NAME_ISSUER_FLAG),
        ) else {
            return missing();
        };
        let signer = &*signer;
        // Without a countersignature this field holds the current time.
        let signed_at = (signer.csCounterSigners > 0).then(|| timestamp(signer.sftVerifyAsOf));
        Signature::Valid {
            signer: name,
            issuer,
            signed_at,
            catalog,
        }
    }
}

fn timestamp(time: FILETIME) -> rustraven_core::Timestamp {
    rustraven_core::Timestamp::from_filetime(
        u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime),
    )
}

/// # Safety
/// `certificate` must be null or a valid certificate.
unsafe fn certificate_name(certificate: *const CERT_CONTEXT, flags: u32) -> Option<String> {
    if certificate.is_null() {
        return None;
    }
    let mut buffer = [0u16; 512];
    // SAFETY: the certificate is valid. The call shortens names that do not fit and always
    // ends them with a null, which the returned length includes.
    let length = unsafe {
        CertGetNameStringW(
            certificate,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            flags,
            None,
            Some(&mut buffer),
        )
    };
    let name = String::from_utf16_lossy(buffer.get(..(length as usize).checked_sub(1)?)?);
    (!name.is_empty()).then_some(name)
}

struct CatalogAdmin(isize);

impl Drop for CatalogAdmin {
    fn drop(&mut self) {
        // SAFETY: the context was acquired successfully and is released once.
        let _ = unsafe { CryptCATAdminReleaseContext(self.0, 0) };
    }
}

struct Catalog<'a>(&'a CatalogAdmin, isize);

impl Drop for Catalog<'_> {
    fn drop(&mut self) {
        // SAFETY: the catalog came from this context, which is still held, and is released
        // once.
        let _ = unsafe { CryptCATAdminReleaseCatalogContext(self.0.0, self.1, 0) };
    }
}

/// Most files of Windows are signed by a list of hashes in a separate, signed file.
fn in_catalogs(file: HANDLE, name: &HSTRING) -> Signature {
    let unknown = |error: windows::core::Error| Signature::Unknown {
        reason: format!(
            "The file has no signature of its own, and the catalogs of Windows could not be \
             searched: {}",
            error.message()
        ),
    };
    // Older catalogs list SHA-1 hashes.
    for algorithm in [w!("SHA256"), w!("SHA1")] {
        match in_catalogs_by(algorithm, file, name) {
            Ok(None) => {}
            Ok(Some(signature)) => return signature,
            Err(error) => return unknown(error),
        }
    }
    Signature::Unsigned
}

fn in_catalogs_by(
    algorithm: PCWSTR,
    file: HANDLE,
    name: &HSTRING,
) -> windows::core::Result<Option<Signature>> {
    let mut admin = 0isize;
    // SAFETY: `admin` is writable and `algorithm` is a valid string.
    unsafe { CryptCATAdminAcquireContext2(&mut admin, None, algorithm, None, None) }?;
    let admin = CatalogAdmin(admin);

    // The longest hash is that of SHA-512.
    let mut hash = [0u8; 64];
    let mut length = hash.len() as u32;
    // SAFETY: `file` is open, and `length` holds the capacity of `hash`.
    unsafe {
        CryptCATAdminCalcHashFromFileHandle2(
            admin.0,
            file,
            &mut length,
            Some(hash.as_mut_ptr()),
            None,
        )
    }?;
    let hash = &mut hash[..length as usize];
    // SAFETY: the context is held and `hash` is valid for the call.
    let catalog = unsafe { CryptCATAdminEnumCatalogFromHash(admin.0, hash, None, None) };
    if catalog == 0 {
        return Ok(None);
    }
    let catalog = Catalog(&admin, catalog);
    let mut info = CATALOG_INFO {
        cbStruct: size_of::<CATALOG_INFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `catalog` is held, and `info` is writable and carries its own size.
    unsafe { CryptCATCatalogInfoFromContext(catalog.1, &mut info, 0) }?;

    // Members of a catalog are named by their hash.
    let tag: String = hash.iter().map(|byte| format!("{byte:02X}")).collect();
    let tag = HSTRING::from(tag);
    let mut subject = WINTRUST_CATALOG_INFO {
        cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32,
        pcwszCatalogFilePath: PCWSTR(info.wszCatalogFile.as_ptr()),
        pcwszMemberTag: PCWSTR(tag.as_ptr()),
        pcwszMemberFilePath: PCWSTR(name.as_ptr()),
        hMemberFile: file,
        pbCalculatedFileHash: hash.as_mut_ptr(),
        cbCalculatedFileHash: length,
        hCatAdmin: admin.0,
        ..Default::default()
    };
    let choice = WINTRUST_DATA_0 {
        pCatalog: &mut subject,
    };
    // SAFETY: `subject` matches the choice, and everything it points to outlives the call.
    Ok(Some(unsafe { verify(WTD_CHOICE_CATALOG, choice, true) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows_file(name: &str) -> std::path::PathBuf {
        Path::new(&std::env::var("SystemRoot").unwrap()).join(name)
    }

    #[test]
    fn windows_files_are_signed_by_microsoft() {
        // The first has its own signature and the second is listed in a catalog.
        for (file, in_catalog) in [("explorer.exe", false), (r"System32\cmd.exe", true)] {
            let Signature::Valid {
                signer,
                issuer,
                signed_at,
                catalog,
            } = signature(&windows_file(file))
            else {
                panic!("{file}: {:?}", signature(&windows_file(file)))
            };
            assert!(signer.starts_with("Microsoft Windows"), "{signer}");
            assert!(issuer.starts_with("Microsoft"), "{issuer}");
            assert!(signed_at.is_some());
            assert_eq!(catalog, in_catalog, "{file}");
        }
    }

    #[test]
    fn a_changed_file_has_an_invalid_signature() {
        let path = std::env::temp_dir().join(format!("rustraven-sig-{}.exe", std::process::id()));
        let mut bytes = std::fs::read(windows_file("explorer.exe")).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xFF;
        std::fs::write(&path, bytes).unwrap();
        let result = signature(&path);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(result, Signature::Invalid { .. }), "{result:?}");
    }

    #[test]
    fn unsigned_and_missing_files_are_told_apart() {
        let this = std::env::current_exe().unwrap();
        assert_eq!(signature(&this), Signature::Unsigned);
        let text = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert_eq!(signature(&text), Signature::Unsigned);
        assert!(matches!(
            signature(Path::new(r"C:\no\such\file.exe")),
            Signature::Unknown { .. }
        ));
    }
}
