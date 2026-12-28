//! The certificate authority for decrypting HTTPS of programs that trust it.
//!
//! It is made on this computer, is different on every computer, and its key can only be
//! read by the user who made it. Creating it changes nothing yet: a program has to trust it.

use std::{
    collections::HashMap,
    fs, io,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose,
};
use rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
};
use rustraven_core::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use ts_rs::TS;

use crate::TrafficError;

const VALID_DAYS: i64 = 365;
const HOST_VALID_DAYS: i64 = 30;
const KEPT_HOSTS: usize = 1_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AuthorityInfo {
    pub name: String,
    /// SHA-256 of the certificate.
    pub fingerprint: String,
    pub expires_at: Timestamp,
    /// Whether Windows trusts it for the current user.
    pub trusted: bool,
    /// The certificate without its key, for programs with their own list, like Firefox.
    pub file: String,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    name: String,
    expires_at: i64,
    certificate: Vec<u8>,
    /// Encrypted by Windows for the current user.
    key: Vec<u8>,
}

pub(crate) struct Authority {
    stored: Stored,
    issuer: Issuer<'static, KeyPair>,
    /// Certificates for hosts, which share one key.
    host_key: KeyPair,
    hosts: Mutex<HashMap<String, Arc<ServerConfig>>>,
}

fn failed(error: impl ToString) -> TrafficError {
    TrafficError::Certificate(error.to_string())
}

fn authority_params(name: &str, now: OffsetDateTime) -> CertificateParams {
    let mut params = CertificateParams::default();
    params.distinguished_name = DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, name);
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    // Good for nothing but websites, even if the key were stolen.
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.not_before = now - Duration::days(1);
    params.not_after = now + Duration::days(VALID_DAYS);
    params
}

/// Where the authority is kept.
pub(crate) struct Place {
    folder: PathBuf,
}

impl Place {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    fn private(&self) -> PathBuf {
        self.folder.join("authority.json")
    }

    fn public(&self) -> PathBuf {
        self.folder.join("rustraven-inspection.crt")
    }

    pub(crate) fn load(&self) -> Result<Option<Authority>, TrafficError> {
        let content = match fs::read(self.private()) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let stored: Stored = serde_json::from_slice(&content).map_err(failed)?;
        let key = rustraven_platform::unprotect(&stored.key)?;
        let key = KeyPair::try_from(key.as_slice()).map_err(failed)?;
        Authority::new(stored, key).map(Some)
    }

    pub(crate) fn create(&self) -> Result<Authority, TrafficError> {
        let key = KeyPair::generate().map_err(failed)?;
        let now = OffsetDateTime::now_utc();
        // Part of the key makes the name unique, so that an old one is not mistaken for it.
        let id = &hex(&Sha256::digest(key.public_key_raw()))[..8];
        let name = format!("RustRaven inspection {id}");
        let params = authority_params(&name, now);
        let certificate = params.self_signed(&key).map_err(failed)?;
        let expires = params.not_after.unix_timestamp() * 1_000_000;
        let stored = Stored {
            name,
            expires_at: expires,
            certificate: certificate.der().to_vec(),
            key: rustraven_platform::protect(key.serialized_der())?,
        };
        fs::create_dir_all(&self.folder)?;
        fs::write(self.public(), certificate.pem())?;
        fs::write(self.private(), serde_json::to_vec(&stored).map_err(failed)?)?;
        Authority::new(stored, key)
    }

    /// Deletes the key. Certificates made with it are worthless from then on.
    pub(crate) fn delete(&self) -> Result<(), TrafficError> {
        for path in [self.private(), self.public()] {
            match fs::remove_file(path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
        }
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Authority {
    fn new(stored: Stored, key: KeyPair) -> Result<Self, TrafficError> {
        let params = authority_params(&stored.name, OffsetDateTime::now_utc());
        Ok(Self {
            stored,
            issuer: Issuer::new(params, key),
            host_key: KeyPair::generate().map_err(failed)?,
            hosts: Mutex::default(),
        })
    }

    pub(crate) fn certificate(&self) -> &[u8] {
        &self.stored.certificate
    }

    pub(crate) fn info(&self, place: &Place) -> Result<AuthorityInfo, TrafficError> {
        Ok(AuthorityInfo {
            name: self.stored.name.clone(),
            fingerprint: hex(&Sha256::digest(&self.stored.certificate)),
            expires_at: Timestamp::from_micros(self.stored.expires_at),
            trusted: rustraven_platform::is_certificate_trusted(&self.stored.certificate)?,
            file: place.public().to_string_lossy().into_owned(),
        })
    }

    /// What a program that trusts the authority accepts as `host`.
    pub(crate) fn server(&self, host: &str) -> Result<Arc<ServerConfig>, TrafficError> {
        let mut hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(config) = hosts.get(host) {
            return Ok(Arc::clone(config));
        }
        let mut params = CertificateParams::new(vec![host.to_owned()]).map_err(failed)?;
        params.distinguished_name = DistinguishedName::new();
        params
            .distinguished_name
            .push(DnType::CommonName, "RustRaven inspection");
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.use_authority_key_identifier_extension = true;
        let now = OffsetDateTime::now_utc();
        params.not_before = now - Duration::days(1);
        params.not_after = now + Duration::days(HOST_VALID_DAYS);
        let certificate = params
            .signed_by(&self.host_key, &self.issuer)
            .map_err(failed)?;
        let key = PrivatePkcs8KeyDer::from(self.host_key.serialized_der().to_vec());
        let mut config = ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .map_err(failed)?
            .with_no_client_auth()
            .with_single_cert(
                vec![
                    certificate.der().clone(),
                    CertificateDer::from(self.stored.certificate.clone()),
                ],
                PrivateKeyDer::Pkcs8(key),
            )
            .map_err(failed)?;
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let config = Arc::new(config);
        if hosts.len() >= KEPT_HOSTS {
            hosts.clear();
        }
        hosts.insert(host.to_owned(), Arc::clone(&config));
        Ok(config)
    }
}

/// `ring` has no post-quantum key exchange yet. The alternative needs a C toolchain.
#[allow(deprecated)]
pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn an_authority_is_kept_with_a_protected_key_and_can_be_removed() {
        let folder = tempfile::tempdir().unwrap();
        let place = Place::new(folder.path().join("inspection"));
        assert!(place.load().unwrap().is_none());
        let created = place.create().unwrap().info(&place).unwrap();
        assert!(!created.trusted, "creating one must not trust it");

        let loaded = place.load().unwrap().unwrap();
        assert_eq!(loaded.info(&place).unwrap(), created);
        let host = loaded.server("example.com").unwrap();
        assert!(Arc::ptr_eq(&host, &loaded.server("example.com").unwrap()));
        assert!(loaded.server("192.0.2.1").is_ok());

        let public = fs::read_to_string(&created.file).unwrap();
        assert!(public.contains("BEGIN CERTIFICATE") && !public.contains("PRIVATE"));

        place.delete().unwrap();
        assert!(place.load().unwrap().is_none());
    }
}
