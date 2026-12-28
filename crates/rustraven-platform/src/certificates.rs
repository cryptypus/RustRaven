//! Keeping a private key for the current user, and the user's own trusted certificates.

use std::{ptr, slice};

use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::{
            CERT_CONTEXT, CERT_FIND_EXISTING, CERT_STORE_ADD_USE_EXISTING, CRYPT_INTEGER_BLOB,
            CRYPTPROTECT_UI_FORBIDDEN, CertAddEncodedCertificateToStore, CertCloseStore,
            CertCreateCertificateContext, CertDeleteCertificateFromStore,
            CertFindCertificateInStore, CertFreeCertificateContext, CertOpenSystemStoreW,
            CryptProtectData, CryptUnprotectData, HCERTSTORE, X509_ASN_ENCODING,
        },
    },
    core::w,
};

use crate::PlatformError;

fn failed(operation: &'static str) -> impl Fn(windows::core::Error) -> PlatformError {
    move |error| PlatformError {
        operation,
        message: error.message(),
    }
}

fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    }
}

/// Copies a blob that Windows allocated, and frees it.
fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if blob.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: Windows returned `cbData` bytes at `pbData`, to be freed with `LocalFree`.
    unsafe {
        let data = slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(blob.pbData.cast())));
        data
    }
}

/// Encrypts so that only the current user on this computer can read it.
pub fn protect(data: &[u8]) -> Result<Vec<u8>, PlatformError> {
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input and output live through the call.
    unsafe {
        CryptProtectData(
            &blob(data),
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut output,
        )
    }
    .map_err(failed("Protecting the key"))?;
    Ok(take(output))
}

pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, PlatformError> {
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input and output live through the call.
    unsafe {
        CryptUnprotectData(
            &blob(data),
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut output,
        )
    }
    .map_err(failed("Reading the key"))?;
    Ok(take(output))
}

/// The certificates that the current user trusts, not those of the whole computer.
struct UserRoots(HCERTSTORE);

impl UserRoots {
    fn open() -> Result<Self, PlatformError> {
        // SAFETY: the name is a constant.
        unsafe { CertOpenSystemStoreW(None, w!("ROOT")) }
            .map(Self)
            .map_err(failed("Opening the trusted certificates"))
    }

    /// The stored copy of a certificate. The caller frees or deletes it.
    fn find(&self, der: &[u8]) -> Option<*mut CERT_CONTEXT> {
        // SAFETY: `der` is only read. The context is freed below.
        unsafe {
            let wanted = CertCreateCertificateContext(X509_ASN_ENCODING, der);
            if wanted.is_null() {
                return None;
            }
            let found = CertFindCertificateInStore(
                self.0,
                X509_ASN_ENCODING,
                0,
                CERT_FIND_EXISTING,
                Some(wanted.cast()),
                None,
            );
            let _ = CertFreeCertificateContext(Some(wanted));
            (!found.is_null()).then_some(found)
        }
    }
}

impl Drop for UserRoots {
    fn drop(&mut self) {
        // SAFETY: the store is open and closed once.
        let _ = unsafe { CertCloseStore(Some(self.0), 0) };
    }
}

pub fn is_certificate_trusted(der: &[u8]) -> Result<bool, PlatformError> {
    let roots = UserRoots::open()?;
    Ok(roots.find(der).is_some_and(|found| {
        // SAFETY: `find` returned a context that is not used any more.
        let _ = unsafe { CertFreeCertificateContext(Some(found)) };
        true
    }))
}

/// Trusts a certificate for the current user. Windows shows its own warning and only goes
/// on if the user agrees, so this waits for them.
pub fn trust_certificate(der: &[u8]) -> Result<(), PlatformError> {
    let roots = UserRoots::open()?;
    // SAFETY: the store is open and `der` is only read.
    unsafe {
        CertAddEncodedCertificateToStore(
            Some(roots.0),
            X509_ASN_ENCODING,
            der,
            CERT_STORE_ADD_USE_EXISTING,
            Some(ptr::null_mut()),
        )
    }
    .map_err(failed("Trusting the certificate"))
}

/// Windows asks the user before it removes the certificate.
pub fn distrust_certificate(der: &[u8]) -> Result<(), PlatformError> {
    let roots = UserRoots::open()?;
    let Some(found) = roots.find(der) else {
        return Ok(());
    };
    // SAFETY: `find` returned a context, which this call frees even when it fails.
    unsafe { CertDeleteCertificateFromStore(found) }.map_err(failed("Removing the certificate"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_only_readable_after_unprotecting() {
        let secret = b"a private key";
        let stored = protect(secret).unwrap_or_else(|e| panic!("{e}"));
        assert!(!stored.windows(secret.len()).any(|part| part == secret));
        assert_eq!(unprotect(&stored).as_deref(), Ok(&secret[..]));
        assert!(unprotect(b"damaged").is_err());
    }

    #[test]
    fn something_that_is_no_certificate_is_not_trusted() {
        assert_eq!(is_certificate_trusted(b"nonsense"), Ok(false));
    }
}
