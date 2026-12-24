//! One verified, resumable, streaming download.

use crate::install::InstallError;
use crate::net::{NetError, Transport};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const CHUNK: usize = 64 * 1024;

pub(crate) fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn leaf(part: &Path) -> String {
    let n = part
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    n.strip_suffix(".part").map(str::to_string).unwrap_or(n)
}

fn io_err(e: std::io::Error) -> InstallError {
    InstallError::Io(e.to_string())
}

fn is_full(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(libc::ENOSPC) || e.kind() == std::io::ErrorKind::StorageFull
}

/// Hash the first `n` bytes of `part`, streamed.
fn hash_existing(part: &Path, n: u64) -> std::io::Result<Sha256> {
    let mut h = Sha256::new();
    let mut f = File::open(part)?.take(n);
    let mut buf = vec![0u8; CHUNK];
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            return Ok(h);
        }
        h.update(&buf[..k]);
    }
}

fn finish(h: Sha256, sha256: &str, part: &Path) -> Result<(), InstallError> {
    if hex(&h.finalize()) == sha256 {
        Ok(())
    } else {
        let _ = fs::remove_file(part);
        Err(InstallError::Checksum { file: leaf(part) })
    }
}

/// Download `url` to `part`, checking `size` and `sha256`.
///
/// Resumes a shorter `part` with a Range request; a server that answers 200 makes it start
/// over. Cancel and network errors keep the part; a checksum mismatch, an oversize body or a
/// full disk delete it.
pub fn fetch_verified(
    t: &dyn Transport,
    url: &str,
    size: u64,
    sha256: &str,
    part: &Path,
    progress: &mut dyn FnMut(u64),
    cancel: &AtomicBool,
) -> Result<(), InstallError> {
    let mut existing = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    if existing > size {
        let _ = fs::remove_file(part);
        existing = 0;
    }
    if existing == size {
        progress(size);
        let h = hash_existing(part, size).map_err(io_err)?;
        return finish(h, sha256, part);
    }
    let mut hasher = if existing > 0 {
        hash_existing(part, existing).map_err(io_err)?
    } else {
        Sha256::new()
    };
    let mut from = existing;
    let mut retried = false;
    let resp = loop {
        let resp = t.get(url, from).map_err(InstallError::Net)?;
        match (resp.status, from) {
            (200, _) => {
                from = 0;
                hasher = Sha256::new();
                break resp;
            }
            (206, f) if f > 0 && resp.range_start == Some(f) => break resp,
            (206 | 416, f) if f > 0 && !retried => {
                // Unusable range answer: start from scratch.
                retried = true;
                let _ = fs::remove_file(part);
                from = 0;
                hasher = Sha256::new();
            }
            (s, _) => return Err(InstallError::Net(NetError::Http(s))),
        }
    };
    if resp.len.is_some_and(|l| from + l > size) {
        let _ = fs::remove_file(part);
        return Err(InstallError::Checksum { file: leaf(part) });
    }
    let mut file = if from > 0 {
        OpenOptions::new().append(true).open(part)
    } else {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(part)
    }
    .map_err(io_err)?;
    let mut written = from;
    progress(written);
    let mut body = resp.body;
    let mut buf = vec![0u8; CHUNK];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(InstallError::Cancelled);
        }
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(InstallError::Net(NetError::from_io(&e))),
        };
        if written + n as u64 > size {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(InstallError::Checksum { file: leaf(part) });
        }
        hasher.update(&buf[..n]);
        if let Err(e) = file.write_all(&buf[..n]) {
            drop(file);
            if is_full(&e) {
                let _ = fs::remove_file(part);
                return Err(InstallError::LowStorage {
                    need: size - written,
                    free: 0,
                });
            }
            return Err(io_err(e));
        }
        written += n as u64;
        progress(written);
    }
    if let Err(e) = file.sync_all() {
        if is_full(&e) {
            let _ = fs::remove_file(part);
            return Err(InstallError::LowStorage {
                need: size - written,
                free: 0,
            });
        }
        return Err(io_err(e));
    }
    if written < size {
        return Err(InstallError::Net(NetError::Other(
            "The connection was interrupted.".into(),
        )));
    }
    finish(hasher, sha256, part)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;

    fn run(t: &FakeTransport, data: &[u8], part: &Path) -> Result<(), InstallError> {
        let cancel = AtomicBool::new(false);
        fetch_verified(
            t,
            "https://h/f",
            data.len() as u64,
            &sha(data),
            part,
            &mut |_| {},
            &cancel,
        )
    }

    #[test]
    fn full_download() {
        let d = tempfile::tempdir().unwrap();
        let data = blob(300_000);
        let t = FakeTransport::new().with("https://h/f", data.clone());
        let part = d.path().join("f.part");
        let mut seen = vec![];
        let cancel = AtomicBool::new(false);
        fetch_verified(
            &t,
            "https://h/f",
            data.len() as u64,
            &sha(&data),
            &part,
            &mut |n| seen.push(n),
            &cancel,
        )
        .unwrap();
        assert_eq!(fs::read(&part).unwrap(), data);
        assert_eq!(*seen.last().unwrap(), data.len() as u64);
        assert!(seen.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(t.requests(), vec![("https://h/f".to_string(), 0)]);
    }

    #[test]
    fn checksum_mismatch_deletes_part() {
        let d = tempfile::tempdir().unwrap();
        let data = blob(1000);
        let mut wrong = data.clone();
        wrong[10] ^= 1;
        let t = FakeTransport::new().with("https://h/f", wrong);
        let part = d.path().join("f.part");
        let r = run(&t, &data, &part);
        assert_eq!(r, Err(InstallError::Checksum { file: "f".into() }));
        assert!(!part.exists());
    }

    #[test]
    fn interrupted_then_resumed_requests_only_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let data = blob(200_000);
        let t = FakeTransport::new().with("https://h/f", data.clone());
        t.cut_next_after(70_000);
        let part = d.path().join("f.part");
        let r = run(&t, &data, &part);
        assert!(matches!(r, Err(InstallError::Net(_))), "{r:?}");
        assert_eq!(fs::metadata(&part).unwrap().len(), 70_000);
        run(&t, &data, &part).unwrap();
        assert_eq!(fs::read(&part).unwrap(), data);
        assert_eq!(
            t.requests(),
            vec![
                ("https://h/f".to_string(), 0),
                ("https://h/f".to_string(), 70_000)
            ]
        );
        assert_eq!(t.bytes_served(), 70_000 + 130_000);
    }

    #[test]
    fn server_ignoring_range_restarts() {
        let d = tempfile::tempdir().unwrap();
        let data = blob(100_000);
        let t = FakeTransport::new().with("https://h/f", data.clone());
        t.set_ranges(false);
        let part = d.path().join("f.part");
        fs::write(&part, &data[..40_000]).unwrap();
        run(&t, &data, &part).unwrap();
        assert_eq!(fs::read(&part).unwrap(), data);
        assert_eq!(t.requests()[0].1, 40_000);
    }

    #[test]
    fn corrupt_part_with_416_restarts() {
        let d = tempfile::tempdir().unwrap();
        let data = blob(50_000);
        let t = FakeTransport::new().with("https://h/f", data.clone());
        let part = d.path().join("f.part");
        fs::write(&part, vec![7u8; 49_000]).unwrap();
        t.force_status_once(416);
        run(&t, &data, &part).unwrap();
        assert_eq!(fs::read(&part).unwrap(), data);
    }

    #[test]
    fn oversize_body_is_aborted() {
        let d = tempfile::tempdir().unwrap();
        let data = blob(10_000);
        let mut big = data.clone();
        big.extend(vec![1u8; 5000]);
        let t = FakeTransport::new().with("https://h/f", big.clone());
        t.hide_length();
        let part = d.path().join("f.part");
        assert_eq!(
            run(&t, &data, &part),
            Err(InstallError::Checksum { file: "f".into() })
        );
        assert!(!part.exists());
        // With a Content-Length it is refused before writing anything.
        let t = FakeTransport::new().with("https://h/f", big);
        assert_eq!(
            run(&t, &data, &part),
            Err(InstallError::Checksum { file: "f".into() })
        );
        assert!(!part.exists());
    }

    #[test]
    fn cancel_keeps_part() {
        let d = tempfile::tempdir().unwrap();
        let data = blob(300_000);
        let t = FakeTransport::new().with("https://h/f", data.clone());
        let part = d.path().join("f.part");
        let cancel = AtomicBool::new(false);
        let r = fetch_verified(
            &t,
            "https://h/f",
            data.len() as u64,
            &sha(&data),
            &part,
            &mut |n| {
                if n >= 100_000 {
                    cancel.store(true, Ordering::Relaxed)
                }
            },
            &cancel,
        );
        assert_eq!(r, Err(InstallError::Cancelled));
        let len = fs::metadata(&part).unwrap().len();
        assert!((100_000..300_000).contains(&len));
    }

    #[test]
    fn complete_part_is_only_verified() {
        let d = tempfile::tempdir().unwrap();
        let data = blob(5000);
        let t = FakeTransport::new().with("https://h/f", data.clone());
        let part = d.path().join("f.part");
        fs::write(&part, &data).unwrap();
        run(&t, &data, &part).unwrap();
        assert!(t.requests().is_empty());
    }

    #[test]
    fn http_errors_keep_part_and_report() {
        let d = tempfile::tempdir().unwrap();
        let t = FakeTransport::new();
        let part = d.path().join("f.part");
        assert_eq!(
            run(&t, b"abc", &part),
            Err(InstallError::Net(NetError::Http(404)))
        );
    }

    #[test]
    fn disk_full_deletes_part() {
        // /dev/full fails every write with ENOSPC; a symlink part points there.
        if !Path::new("/dev/full").exists() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let data = blob(5000);
        let t = FakeTransport::new().with("https://h/f", data.clone());
        let part = d.path().join("f.part");
        std::os::unix::fs::symlink("/dev/full", &part).unwrap();
        let r = run(&t, &data, &part);
        assert!(matches!(r, Err(InstallError::LowStorage { .. })), "{r:?}");
        assert!(fs::symlink_metadata(&part).is_err());
    }
}
