//! Verified, resumable downloads: size and SHA-256 are checked before a file
//! is moved into place.

use crate::net::{NetError, Transport};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Free space to leave untouched on top of what a download needs.
pub const SPACE_MARGIN: u64 = 8 << 20;
const CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadError {
    Net(NetError),
    NoSpace {
        need: u64,
        have: u64,
    },
    /// SHA-256 of the finished file did not match.
    Checksum,
    /// The server sent more bytes than the catalogue says.
    TooLarge,
    Cancelled,
    Io(String),
}

impl DownloadError {
    pub fn message(&self) -> String {
        match self {
            DownloadError::Net(e) => e.message(),
            DownloadError::NoSpace { need, have } => {
                format!(
                    "Not enough free space: {} needed, {} available.",
                    mib(*need),
                    mib(*have)
                )
            }
            DownloadError::Checksum => {
                "The downloaded file is damaged (checksum mismatch). Try again.".into()
            }
            DownloadError::TooLarge => {
                "The server sent more data than expected. The download was discarded.".into()
            }
            DownloadError::Cancelled => "Download cancelled.".into(),
            DownloadError::Io(s) => format!("Could not save the file: {s}"),
        }
    }
}

fn mib(b: u64) -> String {
    format!("{:.1} MB", b as f64 / (1 << 20) as f64)
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl From<NetError> for DownloadError {
    fn from(e: NetError) -> Self {
        DownloadError::Net(e)
    }
}

fn io_err(e: io::Error) -> DownloadError {
    if e.raw_os_error() == Some(libc::ENOSPC) {
        DownloadError::NoSpace { need: 0, have: 0 }
    } else {
        DownloadError::Io(e.to_string())
    }
}

/// Bytes available to unprivileged users on the file system holding `path`
/// (or its nearest existing ancestor).
pub fn free_space(path: &Path) -> io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let mut p: PathBuf = if path.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        path.to_path_buf()
    };
    while !p.exists() {
        match p.parent() {
            Some(q) if !q.as_os_str().is_empty() => p = q.to_path_buf(),
            _ => {
                p = PathBuf::from(".");
                break;
            }
        }
    }
    let c = std::ffi::CString::new(p.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated string and `st` a valid out-pointer.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

/// Lowercase hex SHA-256 of a file, streamed.
pub fn sha256_file(p: &Path) -> io::Result<String> {
    let mut f = File::open(p)?;
    let mut h = Sha256::new();
    hash_reader(&mut f, &mut h)?;
    Ok(hex(h))
}

fn hash_reader(r: &mut dyn Read, h: &mut Sha256) -> io::Result<u64> {
    let mut buf = vec![0u8; CHUNK];
    let mut total = 0;
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) => return Ok(total),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        h.update(&buf[..n]);
        total += n as u64;
    }
}

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

/// Whether trying the next mirror makes sense after this error.
fn try_next_mirror(e: &DownloadError) -> bool {
    matches!(
        e,
        DownloadError::Net(
            NetError::Offline
                | NetError::Timeout
                | NetError::Http(404)
                | NetError::Http(410)
                | NetError::Http(500..=599)
        )
    )
}

/// Download `size` bytes from the first working mirror in `urls` to `dest`,
/// verifying the SHA-256. `dest + ".part"` is kept across failures that can
/// be resumed (dropped connection, cancel) and removed when the data is bad.
/// `extra_need` is further free space the caller needs after the download.
#[allow(clippy::too_many_arguments)]
pub fn fetch_verified(
    t: &dyn Transport,
    urls: &[String],
    size: u64,
    sha256: &str,
    dest: &Path,
    extra_need: u64,
    free: &dyn Fn(&Path) -> io::Result<u64>,
    progress: &mut dyn FnMut(u64),
    cancel: &AtomicBool,
) -> Result<(), DownloadError> {
    let sha256 = sha256.trim().to_ascii_lowercase();
    if dest.is_file() {
        let ok = fs::metadata(dest).map(|m| m.len() == size).unwrap_or(false)
            && sha256_file(dest).map(|h| h == sha256).unwrap_or(false);
        if ok {
            progress(size);
            return Ok(());
        }
    }
    let parent = match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent).map_err(io_err)?;
    let part = part_path(dest);

    let mut part_len = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if part_len > size {
        let _ = fs::remove_file(&part);
        part_len = 0;
    }
    let need = (size - part_len)
        .saturating_add(extra_need)
        .saturating_add(SPACE_MARGIN);
    let have = free(parent).map_err(io_err)?;
    if have < need {
        return Err(DownloadError::NoSpace { need, have });
    }
    if urls.is_empty() {
        return Err(DownloadError::Net(NetError::Other(
            "no download address".into(),
        )));
    }

    let mut last = DownloadError::Net(NetError::Offline);
    for url in urls {
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
        match attempt(
            t, url, size, &sha256, dest, &part, extra_need, free, progress, cancel,
        ) {
            Ok(()) => return Ok(()),
            Err(e) if try_next_mirror(&e) => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

#[allow(clippy::too_many_arguments)]
fn attempt(
    t: &dyn Transport,
    url: &str,
    size: u64,
    sha256: &str,
    dest: &Path,
    part: &Path,
    extra_need: u64,
    free: &dyn Fn(&Path) -> io::Result<u64>,
    progress: &mut dyn FnMut(u64),
    cancel: &AtomicBool,
) -> Result<(), DownloadError> {
    let mut part_len = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    if part_len > size {
        let _ = fs::remove_file(part);
        part_len = 0;
    }
    let mut hasher = Sha256::new();
    if part_len > 0 {
        let mut f = File::open(part).map_err(io_err)?;
        hash_reader(&mut f, &mut hasher).map_err(io_err)?;
    }
    if part_len == size {
        // Complete from an earlier run that stopped before the rename.
        return finish(hasher, sha256, part, dest);
    }

    let mut restarts_left = 1;
    let resp = loop {
        let resp = t.get(url, part_len)?;
        match resp.status {
            200 => {
                if part_len > 0 {
                    part_len = 0;
                    hasher = Sha256::new();
                }
                break resp;
            }
            206 => {
                if resp.range_start == Some(part_len) && part_len > 0 {
                    break resp;
                }
                if part_len > 0 && restarts_left > 0 {
                    restarts_left -= 1;
                    drop(resp);
                    part_len = 0;
                    hasher = Sha256::new();
                    continue;
                }
                return Err(NetError::Other("The server sent an unexpected range.".into()).into());
            }
            416 if part_len > 0 && restarts_left > 0 => {
                restarts_left -= 1;
                drop(resp);
                part_len = 0;
                hasher = Sha256::new();
                continue;
            }
            code => return Err(NetError::Http(code).into()),
        }
    };
    if resp.len.is_some_and(|l| part_len.saturating_add(l) > size) {
        let _ = fs::remove_file(part);
        return Err(DownloadError::TooLarge);
    }

    let mut out = if part_len > 0 {
        let f = OpenOptions::new().append(true).open(part).map_err(io_err)?;
        f.set_len(part_len).map_err(io_err)?;
        f
    } else {
        File::create(part).map_err(io_err)?
    };
    progress(part_len);

    let mut body = resp.body;
    let mut buf = vec![0u8; CHUNK];
    let mut done = part_len;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = out.flush();
            return Err(DownloadError::Cancelled);
        }
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(NetError::from_io(&e).into()),
        };
        if done + n as u64 > size {
            drop(out);
            let _ = fs::remove_file(part);
            return Err(DownloadError::TooLarge);
        }
        if let Err(e) = out.write_all(&buf[..n]) {
            drop(out);
            let _ = fs::remove_file(part);
            return Err(match io_err(e) {
                DownloadError::NoSpace { .. } => {
                    let have = dest.parent().and_then(|p| free(p).ok()).unwrap_or(0);
                    let need = (size - done)
                        .saturating_add(extra_need)
                        .saturating_add(SPACE_MARGIN);
                    DownloadError::NoSpace { need, have }
                }
                other => other,
            });
        }
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(done);
    }
    if done < size {
        let _ = out.flush();
        return Err(NetError::Other(
            "The connection ended before the download was complete.".into(),
        )
        .into());
    }
    out.sync_all().map_err(io_err)?;
    drop(out);
    finish(hasher, sha256, part, dest)
}

fn finish(hasher: Sha256, sha256: &str, part: &Path, dest: &Path) -> Result<(), DownloadError> {
    if hex(hasher) != sha256 {
        let _ = fs::remove_file(part);
        return Err(DownloadError::Checksum);
    }
    if let Ok(f) = File::open(part) {
        let _ = f.sync_all();
    }
    fs::rename(part, dest).map_err(io_err)?;
    if let Some(Ok(d)) = dest.parent().map(File::open) {
        let _ = d.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use std::sync::atomic::AtomicBool;

    const URL: &str = "https://a.example/d.tar.xz";
    const SIZE: usize = 300_000;

    struct Fx {
        dir: tempfile::TempDir,
        data: Vec<u8>,
        sha: String,
        t: FakeTransport,
    }

    fn fx() -> Fx {
        let data = pattern(SIZE);
        let sha = sha_hex(&data);
        let t = FakeTransport::new().with_file(URL, &data);
        Fx {
            dir: tempfile::tempdir().unwrap(),
            data,
            sha,
            t,
        }
    }

    impl Fx {
        fn dest(&self) -> PathBuf {
            self.dir.path().join("d.tar.xz")
        }
        fn run(&self, urls: &[&str], free: u64, cancel: &AtomicBool) -> Result<(), DownloadError> {
            let urls: Vec<String> = urls.iter().map(|s| s.to_string()).collect();
            fetch_verified(
                &self.t,
                &urls,
                SIZE as u64,
                &self.sha,
                &self.dest(),
                0,
                &free_fn(free),
                &mut |_| {},
                cancel,
            )
        }
        fn go(&self) -> Result<(), DownloadError> {
            self.run(&[URL], 1 << 30, &AtomicBool::new(false))
        }
        fn part(&self) -> PathBuf {
            part_path(&self.dest())
        }
    }

    #[test]
    fn fresh_download() {
        let f = fx();
        let mut seen = Vec::new();
        let urls = [URL.to_string()];
        fetch_verified(
            &f.t,
            &urls,
            SIZE as u64,
            &f.sha,
            &f.dest(),
            0,
            &free_fn(1 << 30),
            &mut |d| seen.push(d),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(fs::read(f.dest()).unwrap(), f.data);
        assert!(!f.part().exists());
        assert_eq!(*seen.last().unwrap(), SIZE as u64);
        assert!(seen.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(f.t.requests(), vec![(URL.to_string(), 0)]);
    }

    #[test]
    fn resume_after_drop() {
        let f = fx();
        f.t.cut_next(100_000);
        let e = f.go().unwrap_err();
        assert!(matches!(e, DownloadError::Net(_)), "{e:?}");
        let have = fs::metadata(f.part()).unwrap().len();
        assert!(have >= 100_000 && have < SIZE as u64);
        f.go().unwrap();
        assert_eq!(fs::read(f.dest()).unwrap(), f.data);
        assert_eq!(f.t.requests()[1], (URL.to_string(), have));
        assert_eq!(f.t.request_count(), 2);
    }

    #[test]
    fn server_ignoring_range_restarts() {
        let f = fx();
        fs::write(f.part(), &f.data[..50_000]).unwrap();
        f.t.ignore_range(true);
        f.go().unwrap();
        assert_eq!(fs::read(f.dest()).unwrap(), f.data);
        assert_eq!(f.t.request_count(), 1);
    }

    #[test]
    fn range_416_retries_once_from_zero() {
        let f = fx();
        fs::write(f.part(), &f.data[..50_000]).unwrap();
        f.t.range_416(true);
        f.go().unwrap();
        assert_eq!(fs::read(f.dest()).unwrap(), f.data);
        assert_eq!(
            f.t.requests(),
            vec![(URL.to_string(), 50_000), (URL.to_string(), 0)]
        );
    }

    #[test]
    fn wrong_content_range_start_restarts() {
        let f = fx();
        fs::write(f.part(), &f.data[..50_000]).unwrap();
        f.t.lie_range_start(Some(10));
        // Every ranged answer lies: restart from 0 (a plain 200) succeeds.
        f.go().unwrap();
        assert_eq!(fs::read(f.dest()).unwrap(), f.data);
        assert_eq!(
            f.t.requests(),
            vec![(URL.to_string(), 50_000), (URL.to_string(), 0)]
        );
    }

    #[test]
    fn corrupt_part_is_caught() {
        let f = fx();
        let mut bad = f.data[..50_000].to_vec();
        bad[7] ^= 0xff;
        fs::write(f.part(), &bad).unwrap();
        assert_eq!(f.go(), Err(DownloadError::Checksum));
        assert!(!f.part().exists());
        assert!(!f.dest().exists());
    }

    #[test]
    fn oversize_body() {
        let f = fx();
        f.t.body_adjust(1000);
        assert_eq!(f.go(), Err(DownloadError::TooLarge));
        assert!(!f.part().exists());
        assert!(!f.dest().exists());
    }

    #[test]
    fn short_body_keeps_part() {
        let f = fx();
        f.t.body_adjust(-1000);
        assert!(matches!(f.go(), Err(DownloadError::Net(_))));
        assert_eq!(fs::metadata(f.part()).unwrap().len(), SIZE as u64 - 1000);
    }

    #[test]
    fn checksum_mismatch_deletes_part() {
        let mut f = fx();
        f.sha = sha_hex(b"something else");
        assert_eq!(f.go(), Err(DownloadError::Checksum));
        assert!(!f.part().exists());
        assert!(!f.dest().exists());
    }

    #[test]
    fn cancel_keeps_part() {
        let f = fx();
        let cancel = AtomicBool::new(false);
        let urls = [URL.to_string()];
        let r = fetch_verified(
            &f.t,
            &urls,
            SIZE as u64,
            &f.sha,
            &f.dest(),
            0,
            &free_fn(1 << 30),
            &mut |d| {
                if d >= 100_000 {
                    cancel.store(true, Ordering::Relaxed)
                }
            },
            &cancel,
        );
        assert_eq!(r, Err(DownloadError::Cancelled));
        let have = fs::metadata(f.part()).unwrap().len();
        assert!(have >= 100_000 && have < SIZE as u64);
        assert!(!f.dest().exists());
        // and it resumes
        f.go().unwrap();
        assert_eq!(fs::read(f.dest()).unwrap(), f.data);
    }

    #[test]
    fn no_space_before_any_request() {
        let f = fx();
        let r = f.run(&[URL], 1000, &AtomicBool::new(false));
        assert_eq!(
            r,
            Err(DownloadError::NoSpace {
                need: SIZE as u64 + SPACE_MARGIN,
                have: 1000
            })
        );
        assert_eq!(f.t.request_count(), 0);
        assert!(!f.part().exists());
    }

    #[test]
    fn space_need_counts_part_and_extra() {
        let f = fx();
        fs::write(f.part(), &f.data[..100_000]).unwrap();
        let urls = [URL.to_string()];
        let r = fetch_verified(
            &f.t,
            &urls,
            SIZE as u64,
            &f.sha,
            &f.dest(),
            5000,
            &free_fn(0),
            &mut |_| {},
            &AtomicBool::new(false),
        );
        assert_eq!(
            r,
            Err(DownloadError::NoSpace {
                need: 200_000 + 5000 + SPACE_MARGIN,
                have: 0
            })
        );
        assert_eq!(f.t.request_count(), 0);
    }

    #[test]
    fn complete_dest_skips_network() {
        let f = fx();
        fs::write(f.dest(), &f.data).unwrap();
        f.go().unwrap();
        assert_eq!(f.t.request_count(), 0);
    }

    #[test]
    fn stale_dest_is_replaced() {
        let f = fx();
        fs::write(f.dest(), b"old").unwrap();
        f.go().unwrap();
        assert_eq!(fs::read(f.dest()).unwrap(), f.data);
    }

    #[test]
    fn complete_part_is_finished_without_network() {
        let f = fx();
        fs::write(f.part(), &f.data).unwrap();
        f.go().unwrap();
        assert_eq!(f.t.request_count(), 0);
        assert!(f.dest().exists());
    }

    #[test]
    fn mirror_fallback_after_404() {
        let f = fx();
        const M2: &str = "https://b.example/d.tar.xz";
        f.t.set_file(M2, &f.data);
        f.t.set_status(URL, 404);
        f.run(&[URL, M2], 1 << 30, &AtomicBool::new(false)).unwrap();
        assert_eq!(
            f.t.requests(),
            vec![(URL.to_string(), 0), (M2.to_string(), 0)]
        );
        assert_eq!(fs::read(f.dest()).unwrap(), f.data);
    }

    #[test]
    fn mirror_fallback_after_offline_and_5xx() {
        let f = fx();
        const M2: &str = "https://b.example/x";
        const M3: &str = "https://c.example/x";
        f.t.fail_url(URL, NetError::Offline);
        f.t.set_status(M2, 503);
        f.t.set_file(M3, &f.data);
        f.run(&[URL, M2, M3], 1 << 30, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(f.t.request_count(), 3);
    }

    #[test]
    fn checksum_stops_mirror_loop() {
        let mut f = fx();
        const M2: &str = "https://b.example/d";
        f.t.set_file(M2, &f.data);
        f.sha = sha_hex(b"nope");
        assert_eq!(
            f.run(&[URL, M2], 1 << 30, &AtomicBool::new(false)),
            Err(DownloadError::Checksum)
        );
        assert_eq!(f.t.request_count(), 1);
    }

    #[test]
    fn all_mirrors_fail_reports_last() {
        let f = fx();
        f.t.set_status(URL, 404);
        f.t.fail_url("https://b.example/x", NetError::Offline);
        let r = f.run(
            &[URL, "https://b.example/x"],
            1 << 30,
            &AtomicBool::new(false),
        );
        assert_eq!(r, Err(DownloadError::Net(NetError::Offline)));
    }

    #[test]
    fn http_error_status() {
        let f = fx();
        f.t.set_status(URL, 403);
        assert_eq!(f.go(), Err(DownloadError::Net(NetError::Http(403))));
    }

    #[test]
    fn offline_message_through_download_error() {
        let f = fx();
        f.t.fail_with(Some(NetError::Offline));
        let e = f.go().unwrap_err();
        assert_eq!(e, DownloadError::Net(NetError::Offline));
        assert_eq!(
            e.message(),
            "No internet connection. Turn on Wi-Fi and try again."
        );
    }

    #[test]
    fn free_space_and_sha() {
        let d = tempfile::tempdir().unwrap();
        assert!(free_space(d.path()).unwrap() > 0);
        assert!(free_space(&d.path().join("not/yet/there")).unwrap() > 0);
        let p = d.path().join("f");
        fs::write(&p, b"abc").unwrap();
        assert_eq!(
            sha256_file(&p).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
