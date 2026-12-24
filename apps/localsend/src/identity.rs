//! Self-signed certificate and fingerprint (sha256 of the certificate DER, lower-case hex).

use crate::{hex, Error, Result};
use rustls_pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use std::path::Path;

pub struct Identity {
    pub cert: CertificateDer<'static>,
    pub key: PrivateKeyDer<'static>,
    pub fingerprint: String,
    cert_pem: String,
    key_pem: String,
}

pub fn fingerprint_of(der: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, der).as_ref())
}

impl Identity {
    pub fn generate() -> Result<Identity> {
        let ck = rcgen::generate_simple_self_signed(vec!["localsend.local".to_string()])
            .map_err(|e| Error::Tls(e.to_string()))?;
        Self::from_pems(ck.cert.pem(), ck.signing_key.serialize_pem())
    }

    fn from_pems(cert_pem: String, key_pem: String) -> Result<Identity> {
        let cert = CertificateDer::from_pem_slice(cert_pem.as_bytes())
            .map_err(|e| Error::Tls(e.to_string()))?;
        let key = PrivateKeyDer::from_pem_slice(key_pem.as_bytes())
            .map_err(|e| Error::Tls(e.to_string()))?;
        let fingerprint = fingerprint_of(cert.as_ref());
        Ok(Identity {
            cert,
            key,
            fingerprint,
            cert_pem,
            key_pem,
        })
    }

    /// Load `cert.pem`/`key.pem` from `dir`, generating and saving them when missing or unreadable.
    pub fn load_or_create(dir: &Path) -> Result<Identity> {
        let (c, k) = (dir.join("cert.pem"), dir.join("key.pem"));
        if let (Ok(cp), Ok(kp)) = (std::fs::read_to_string(&c), std::fs::read_to_string(&k)) {
            if let Ok(id) = Self::from_pems(cp, kp) {
                return Ok(id);
            }
        }
        let id = Self::generate()?;
        std::fs::create_dir_all(dir)?;
        std::fs::write(&c, &id.cert_pem)?;
        std::fs::write(&k, &id.key_pem)?;
        Ok(id)
    }

    pub(crate) fn clone_key(&self) -> PrivateKeyDer<'static> {
        self.key.clone_key()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_and_reload() {
        let d = tempfile::tempdir().unwrap();
        let a = Identity::load_or_create(d.path()).unwrap();
        assert_eq!(a.fingerprint.len(), 64);
        let b = Identity::load_or_create(d.path()).unwrap();
        assert_eq!(a.fingerprint, b.fingerprint);
        assert_eq!(a.fingerprint, fingerprint_of(a.cert.as_ref()));
    }

    #[test]
    fn sha256_known() {
        assert_eq!(
            fingerprint_of(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
