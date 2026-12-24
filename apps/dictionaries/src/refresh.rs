//! Fetch a newer signed catalogue published as a release asset.

use crate::net::{NetError, Transport};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Where the latest rosie-apps release keeps its assets.
pub const DEFAULT_BASE: &str = "https://github.com/tahuffman1s/rosie-apps/releases/latest/download";
pub const CAT_NAME: &str = "dictionaries-catalogue.json";
const SIG_MAX: u64 = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshError {
    Net(NetError),
    /// The catalogue or its signature is not there (404).
    NotPublished,
    BadSignature,
    TooLarge,
}

impl RefreshError {
    pub fn message(&self) -> String {
        match self {
            RefreshError::Net(e) => e.message(),
            RefreshError::NotPublished => "No newer dictionary list has been published yet.".into(),
            RefreshError::BadSignature => {
                "The dictionary list could not be verified and was ignored.".into()
            }
            RefreshError::TooLarge => {
                "The dictionary list is unexpectedly large and was ignored.".into()
            }
        }
    }
}

impl std::fmt::Display for RefreshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl From<NetError> for RefreshError {
    fn from(e: NetError) -> Self {
        RefreshError::Net(e)
    }
}

/// Removes the scratch files however we leave.
struct Cleanup(Vec<PathBuf>);
impl Drop for Cleanup {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = fs::remove_file(p);
        }
    }
}

fn get_bounded(t: &dyn Transport, url: &str, max: u64, to: &Path) -> Result<(), RefreshError> {
    let resp = t.get(url, 0)?;
    match resp.status {
        200 => {}
        404 | 410 => return Err(RefreshError::NotPublished),
        c => return Err(NetError::Http(c).into()),
    }
    if resp.len.is_some_and(|l| l > max) {
        return Err(RefreshError::TooLarge);
    }
    let mut data = Vec::new();
    resp.body
        .take(max + 1)
        .read_to_end(&mut data)
        .map_err(|e| RefreshError::Net(NetError::from_io(&e)))?;
    if data.len() as u64 > max {
        return Err(RefreshError::TooLarge);
    }
    let mut f = File::create(to).map_err(|e| RefreshError::Net(NetError::Other(e.to_string())))?;
    f.write_all(&data)
        .map_err(|e| RefreshError::Net(NetError::Other(e.to_string())))?;
    Ok(())
}

/// Download `<base>/<name>` and `<base>/<name>.minisig` into `scratch` (the
/// signature's trusted comment carries the file name, so the file keeps it),
/// verify against `pubkey` and return the file's bytes. Scratch files are
/// removed afterwards.
pub fn fetch_signed(
    t: &dyn Transport,
    base: &str,
    name: &str,
    pubkey: &str,
    max_bytes: u64,
    scratch: &Path,
) -> Result<Vec<u8>, RefreshError> {
    let base = base.trim_end_matches('/');
    fs::create_dir_all(scratch).map_err(|e| RefreshError::Net(NetError::Other(e.to_string())))?;
    let file = scratch.join(name);
    let sig = scratch.join(format!("{name}.minisig"));
    let _guard = Cleanup(vec![file.clone(), sig.clone()]);
    get_bounded(t, &format!("{base}/{name}"), max_bytes, &file)?;
    get_bounded(t, &format!("{base}/{name}.minisig"), SIG_MAX, &sig)?;
    rosie_update::verify_file(&file, &sig, pubkey).map_err(|_| RefreshError::BadSignature)?;
    fs::read(&file).map_err(|e| RefreshError::Net(NetError::Other(e.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::FakeTransport;

    const BASE: &str = "https://rel.example/dl";

    struct Fx {
        dir: tempfile::TempDir,
        pubkey: String,
        seckey: PathBuf,
        body: Vec<u8>,
        sig: Vec<u8>,
        t: FakeTransport,
    }

    fn fx() -> Fx {
        let dir = tempfile::tempdir().unwrap();
        let (pk, sk) = rosie_update::keygen(&dir.path().join("keys")).unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        let file = src.join(CAT_NAME);
        let body = br#"{"dictionaries":[]}"#.to_vec();
        fs::write(&file, &body).unwrap();
        let sigp = rosie_update::sign_file(&sk, &file).unwrap();
        let sig = fs::read(sigp).unwrap();
        let t = FakeTransport::new()
            .with_file(&format!("{BASE}/{CAT_NAME}"), &body)
            .with_file(&format!("{BASE}/{CAT_NAME}.minisig"), &sig);
        Fx {
            pubkey: fs::read_to_string(pk).unwrap(),
            seckey: sk,
            body,
            sig,
            t,
            dir,
        }
    }

    fn run(f: &Fx, max: u64) -> (Result<Vec<u8>, RefreshError>, PathBuf) {
        let scratch = f.dir.path().join("scratch");
        (
            fetch_signed(&f.t, BASE, CAT_NAME, &f.pubkey, max, &scratch),
            scratch,
        )
    }

    #[test]
    fn good_signature() {
        let f = fx();
        let (r, scratch) = run(&f, 1 << 20);
        assert_eq!(r.unwrap(), f.body);
        assert_eq!(fs::read_dir(scratch).unwrap().count(), 0);
        let _ = &f.seckey;
    }

    #[test]
    fn trailing_slash_in_base() {
        let f = fx();
        let scratch = f.dir.path().join("s");
        let r = fetch_signed(
            &f.t,
            &format!("{BASE}/"),
            CAT_NAME,
            &f.pubkey,
            1 << 20,
            &scratch,
        );
        assert_eq!(r.unwrap(), f.body);
    }

    #[test]
    fn tampered_file() {
        let f = fx();
        let mut bad = f.body.clone();
        bad[3] ^= 1;
        f.t.set_file(&format!("{BASE}/{CAT_NAME}"), &bad);
        let (r, scratch) = run(&f, 1 << 20);
        assert_eq!(r, Err(RefreshError::BadSignature));
        assert_eq!(fs::read_dir(scratch).unwrap().count(), 0);
    }

    #[test]
    fn wrong_key() {
        let mut f = fx();
        let (pk, _) = rosie_update::keygen(&f.dir.path().join("other")).unwrap();
        f.pubkey = fs::read_to_string(pk).unwrap();
        assert_eq!(run(&f, 1 << 20).0, Err(RefreshError::BadSignature));
    }

    #[test]
    fn garbage_signature() {
        let f = fx();
        f.t.set_file(&format!("{BASE}/{CAT_NAME}.minisig"), b"not a signature");
        assert_eq!(run(&f, 1 << 20).0, Err(RefreshError::BadSignature));
    }

    #[test]
    fn missing_signature_is_not_published() {
        let f = fx();
        f.t.set_status(&format!("{BASE}/{CAT_NAME}.minisig"), 404);
        let (r, scratch) = run(&f, 1 << 20);
        assert_eq!(r, Err(RefreshError::NotPublished));
        assert_eq!(fs::read_dir(scratch).unwrap().count(), 0);
    }

    #[test]
    fn missing_catalogue_is_not_published() {
        let f = fx();
        f.t.set_status(&format!("{BASE}/{CAT_NAME}"), 404);
        assert_eq!(run(&f, 1 << 20).0, Err(RefreshError::NotPublished));
    }

    #[test]
    fn oversize() {
        let f = fx();
        assert_eq!(run(&f, 5).0, Err(RefreshError::TooLarge));
        // a server that lies about (omits) the length is still bounded
        f.t.body_adjust(0);
    }

    #[test]
    fn offline_and_other_status() {
        let f = fx();
        f.t.fail_with(Some(NetError::Offline));
        let r = run(&f, 1 << 20).0.unwrap_err();
        assert_eq!(r, RefreshError::Net(NetError::Offline));
        assert!(r.message().starts_with("No internet"));
        f.t.fail_with(None);
        f.t.set_status(&format!("{BASE}/{CAT_NAME}"), 500);
        assert_eq!(
            run(&f, 1 << 20).0,
            Err(RefreshError::Net(NetError::Http(500)))
        );
        let _ = &f.sig;
    }
}
