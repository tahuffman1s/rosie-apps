//! Fetching a newer signed catalogue.

use crate::catalog::{self, Catalogue};
use crate::net::{NetError, Transport};
use std::fs;
use std::io::Read;
use std::path::Path;

pub const CAT_NAME: &str = "catalogue.json";
pub const SIG_NAME: &str = "catalogue.json.minisig";
/// Where releases of rosie-apps are served from.
pub const DEFAULT_BASE: &str = "https://github.com/tahuffman1s/rosie-apps/releases/latest/download";
const MAX_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshError {
    Net(NetError),
    BadSignature,
    Invalid(String),
}

impl RefreshError {
    pub fn message(&self) -> String {
        match self {
            RefreshError::Net(e) => e.message(),
            RefreshError::BadSignature => {
                "The font list could not be verified, so it was not used.".into()
            }
            RefreshError::Invalid(_) => "The font list on the server is not valid.".into(),
        }
    }
}

impl std::fmt::Display for RefreshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for RefreshError {}

fn io(e: std::io::Error) -> RefreshError {
    RefreshError::Invalid(e.to_string())
}

/// `Ok(None)` for a 404 (nothing published yet).
fn download(t: &dyn Transport, url: &str, to: &Path) -> Result<Option<()>, RefreshError> {
    let resp = t.get(url, 0).map_err(RefreshError::Net)?;
    match resp.status {
        200 => {}
        404 => return Ok(None),
        s => return Err(RefreshError::Net(NetError::Http(s))),
    }
    let mut data = Vec::new();
    resp.body
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|e| RefreshError::Net(NetError::from_io(&e)))?;
    if data.len() as u64 > MAX_BYTES {
        return Err(RefreshError::Invalid("file too large".into()));
    }
    fs::write(to, data).map_err(io)?;
    Ok(Some(()))
}

/// Download, verify and (if newer than `current_version`) cache the signed catalogue.
pub fn refresh(
    t: &dyn Transport,
    base: &str,
    pubkey: &str,
    cache_dir: &Path,
    current_version: u64,
) -> Result<Option<Catalogue>, RefreshError> {
    fs::create_dir_all(cache_dir).map_err(io)?;
    let base = base.trim_end_matches('/');
    let (tj, ts) = (
        cache_dir.join(".catalogue.json.new"),
        cache_dir.join(".catalogue.json.minisig.new"),
    );
    let cleanup = || {
        let _ = fs::remove_file(&tj);
        let _ = fs::remove_file(&ts);
    };
    let r = (|| {
        if download(t, &format!("{base}/fonts-catalogue.json"), &tj)?.is_none() {
            return Ok(None);
        }
        if download(t, &format!("{base}/fonts-catalogue.json.minisig"), &ts)?.is_none() {
            return Ok(None);
        }
        rosie_update::verify_file(&tj, &ts, pubkey).map_err(|_| RefreshError::BadSignature)?;
        let cat = catalog::parse(&fs::read(&tj).map_err(io)?)
            .map_err(|e| RefreshError::Invalid(e.to_string()))?;
        if cat.version <= current_version {
            return Ok(None);
        }
        fs::rename(&ts, cache_dir.join(SIG_NAME)).map_err(io)?;
        fs::rename(&tj, cache_dir.join(CAT_NAME)).map_err(io)?;
        Ok(Some(cat))
    })();
    cleanup();
    r
}

/// The cached catalogue, if its signature still verifies.
pub fn load_cached(cache_dir: &Path, pubkey: &str) -> Option<Catalogue> {
    let (j, s) = (cache_dir.join(CAT_NAME), cache_dir.join(SIG_NAME));
    rosie_update::verify_file(&j, &s, pubkey).ok()?;
    catalog::parse(&fs::read(&j).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::FakeTransport;
    use serde_json::json;

    const BASE: &str = "https://h/dl";

    struct Fx {
        d: tempfile::TempDir,
        pubkey: String,
        secret: std::path::PathBuf,
    }

    fn keys() -> Fx {
        let d = tempfile::tempdir().unwrap();
        let (p, s) = rosie_update::keygen(&d.path().join("k")).unwrap();
        let text = fs::read_to_string(p).unwrap();
        Fx {
            d,
            pubkey: text,
            secret: s,
        }
    }

    fn doc(version: u64) -> Vec<u8> {
        serde_json::to_vec(&json!({"format":1,"version":version,"generated":"x","families":[]}))
            .unwrap()
    }

    fn signed(fx: &Fx, t: &FakeTransport, json: &[u8]) {
        let p = fx.d.path().join("pub.json");
        fs::write(&p, json).unwrap();
        let sig = rosie_update::sign_file(&fx.secret, &p).unwrap();
        t.put(&format!("{BASE}/fonts-catalogue.json"), json.to_vec());
        t.put(
            &format!("{BASE}/fonts-catalogue.json.minisig"),
            fs::read(sig).unwrap(),
        );
    }

    #[test]
    fn good_signature_accepted_and_cached() {
        let fx = keys();
        let t = FakeTransport::new();
        signed(&fx, &t, &doc(7));
        let cache = fx.d.path().join("cache");
        let c = refresh(&t, BASE, &fx.pubkey, &cache, 3).unwrap().unwrap();
        assert_eq!(c.version, 7);
        assert_eq!(load_cached(&cache, &fx.pubkey).unwrap().version, 7);
        let names: Vec<_> = fs::read_dir(&cache)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
    }

    #[test]
    fn tampered_json_rejected() {
        let fx = keys();
        let t = FakeTransport::new();
        signed(&fx, &t, &doc(7));
        t.put(&format!("{BASE}/fonts-catalogue.json"), doc(9));
        let cache = fx.d.path().join("cache");
        assert_eq!(
            refresh(&t, BASE, &fx.pubkey, &cache, 0),
            Err(RefreshError::BadSignature)
        );
        assert!(load_cached(&cache, &fx.pubkey).is_none());
    }

    #[test]
    fn wrong_key_rejected() {
        let fx = keys();
        let other = keys();
        let t = FakeTransport::new();
        signed(&fx, &t, &doc(7));
        let cache = fx.d.path().join("cache");
        assert_eq!(
            refresh(&t, BASE, &other.pubkey, &cache, 0),
            Err(RefreshError::BadSignature)
        );
    }

    #[test]
    fn nothing_published_and_not_newer_give_none() {
        let fx = keys();
        let cache = fx.d.path().join("cache");
        let t = FakeTransport::new();
        assert_eq!(refresh(&t, BASE, &fx.pubkey, &cache, 0), Ok(None));
        signed(&fx, &t, &doc(4));
        assert_eq!(refresh(&t, BASE, &fx.pubkey, &cache, 4), Ok(None));
        assert_eq!(refresh(&t, BASE, &fx.pubkey, &cache, 9), Ok(None));
        assert!(!cache.join(CAT_NAME).exists());
        assert!(
            fs::read_dir(&cache).unwrap().next().is_none(),
            "temp files left behind"
        );
    }

    #[test]
    fn server_error_and_invalid_document() {
        let fx = keys();
        let cache = fx.d.path().join("cache");
        let t = FakeTransport::new();
        t.force_status_once(500);
        assert_eq!(
            refresh(&t, BASE, &fx.pubkey, &cache, 0),
            Err(RefreshError::Net(NetError::Http(500)))
        );
        signed(&fx, &t, b"{\"format\":9,\"families\":[]}");
        assert!(matches!(
            refresh(&t, BASE, &fx.pubkey, &cache, 0),
            Err(RefreshError::Invalid(_))
        ));
    }

    #[test]
    fn cached_file_is_reverified() {
        let fx = keys();
        let t = FakeTransport::new();
        signed(&fx, &t, &doc(7));
        let cache = fx.d.path().join("cache");
        refresh(&t, BASE, &fx.pubkey, &cache, 0).unwrap().unwrap();
        fs::write(cache.join(CAT_NAME), doc(99)).unwrap();
        assert!(load_cached(&cache, &fx.pubkey).is_none());
        assert!(load_cached(&fx.d.path().join("nothing"), &fx.pubkey).is_none());
    }
}
