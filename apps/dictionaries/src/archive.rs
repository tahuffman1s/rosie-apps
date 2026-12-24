//! Streaming readers for the archives dictionaries come in: `.tar.xz`, `.tar.gz` and Debian
//! `.deb` packages. Everything is a stream with bounded memory; nothing is ever extracted by
//! path: the caller gets each regular file's sanitised relative path and a reader, and
//! decides itself where (and whether) to write it. Archives are untrusted input.

use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::thread::JoinHandle;

/// Bounds on what an archive may contain.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Members of any kind.
    pub max_entries: usize,
    /// Sum of the declared sizes of all regular files.
    pub max_total: u64,
    /// Declared size of one regular file.
    pub max_file: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_entries: 10_000,
            max_total: 4 << 30,
            max_file: 3 << 30,
        }
    }
}

#[derive(Debug)]
pub enum ArchiveError {
    Io(io::Error),
    /// A member path that could escape the destination.
    Unsafe(String),
    /// A limit was exceeded.
    TooLarge,
    Corrupt(String),
    Cancelled,
}

impl From<io::Error> for ArchiveError {
    /// Decoder and truncation errors mean a damaged archive; anything else is the disk.
    fn from(e: io::Error) -> ArchiveError {
        match e.kind() {
            io::ErrorKind::UnexpectedEof
            | io::ErrorKind::InvalidData
            | io::ErrorKind::InvalidInput => ArchiveError::Corrupt(e.to_string()),
            _ => ArchiveError::Io(e),
        }
    }
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArchiveError::Io(e) => write!(f, "i/o error: {e}"),
            ArchiveError::Unsafe(p) => write!(f, "unsafe path in archive: {p}"),
            ArchiveError::TooLarge => write!(f, "archive too large"),
            ArchiveError::Corrupt(m) => write!(f, "corrupt archive: {m}"),
            ArchiveError::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for ArchiveError {}

/// `p` as a relative path made of normal components only (`./` is dropped). `None` for
/// absolute paths, `..`, a root or prefix, or when nothing is left.
pub fn safe_rel(p: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(n) => out.push(n),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

const CHUNK: usize = 64 * 1024;

struct ChanWriter {
    tx: std::sync::mpsc::SyncSender<io::Result<Vec<u8>>>,
    buf: Vec<u8>,
}

impl ChanWriter {
    fn send_buf(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let b = std::mem::replace(&mut self.buf, Vec::with_capacity(CHUNK));
        self.tx
            .send(Ok(b))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "reader dropped"))
    }
}

impl Write for ChanWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let room = CHUNK - self.buf.len();
        let n = room.min(data.len());
        self.buf.extend_from_slice(&data[..n]);
        if self.buf.len() >= CHUNK {
            self.send_buf()?;
        }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The reader end of [`xz_reader`].
pub struct XzReader {
    rx: Option<Receiver<io::Result<Vec<u8>>>>,
    cur: Vec<u8>,
    pos: usize,
    handle: Option<JoinHandle<()>>,
}

impl Read for XzReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        while self.pos >= self.cur.len() {
            let Some(rx) = &self.rx else { return Ok(0) };
            match rx.recv() {
                Ok(Ok(b)) => {
                    self.cur = b;
                    self.pos = 0;
                }
                Ok(Err(e)) => {
                    self.rx = None;
                    return Err(e);
                }
                Err(_) => {
                    // The decoder thread is gone: a clean end, unless it panicked.
                    self.rx = None;
                    if let Some(h) = self.handle.take() {
                        if h.join().is_err() {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "xz decoder failed",
                            ));
                        }
                    }
                    return Ok(0);
                }
            }
        }
        let n = out.len().min(self.cur.len() - self.pos);
        out[..n].copy_from_slice(&self.cur[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Decodes an `.xz` stream on a helper thread (lzma-rs pushes, it cannot be pulled) and hands
/// the output over in ~64 KiB chunks through a small bounded queue, so memory stays bounded
/// whatever the input. Decode errors come out of `read` as `InvalidData`. Dropping the reader
/// ends the thread at its next chunk.
pub fn xz_reader<R: Read + Send + 'static>(r: R) -> impl Read + Send {
    let (tx, rx) = sync_channel::<io::Result<Vec<u8>>>(4);
    let handle = std::thread::spawn(move || {
        let mut input = BufReader::with_capacity(CHUNK, r);
        let mut w = ChanWriter {
            tx: tx.clone(),
            buf: Vec::with_capacity(CHUNK),
        };
        let res = lzma_rs::xz_decompress(&mut input, &mut w);
        match res {
            Ok(()) => {
                let _ = w.send_buf();
            }
            Err(e) => {
                let kind = match &e {
                    lzma_rs::error::Error::IoError(io) => io.kind(),
                    _ => io::ErrorKind::InvalidData,
                };
                if kind != io::ErrorKind::BrokenPipe {
                    let _ = w.send_buf();
                    let _ = tx.send(Err(io::Error::new(kind, format!("xz: {e}"))));
                }
            }
        }
    });
    XzReader {
        rx: Some(rx),
        cur: Vec::new(),
        pos: 0,
        handle: Some(handle),
    }
}

/// Decodes gzip (all members) as it is read.
pub fn gz_reader<R: Read>(r: R) -> impl Read {
    flate2::read::MultiGzDecoder::new(BufReader::with_capacity(CHUNK, r))
}

/// What `each_tar_file` calls for every regular file: path, declared size, content.
pub type Visit<'a> = dyn FnMut(&Path, u64, &mut dyn Read) -> Result<(), ArchiveError> + 'a;

/// Walks the members of a tar stream. Regular files go to `visit` with a sanitised relative
/// path, the declared size and a reader for the content; directories, links, devices and
/// fifos are skipped (nothing is ever created from them). A member path that is absolute or
/// contains `..` condemns the whole archive.
pub fn each_tar_file<R: Read>(
    r: R,
    limits: &Limits,
    cancel: &AtomicBool,
    visit: &mut Visit,
) -> Result<(), ArchiveError> {
    let mut ar = tar::Archive::new(r);
    let mut count = 0usize;
    let mut total = 0u64;
    for entry in ar.entries().map_err(tar_err)? {
        if cancel.load(Ordering::Relaxed) {
            return Err(ArchiveError::Cancelled);
        }
        let mut entry = entry.map_err(tar_err)?;
        count += 1;
        if count > limits.max_entries {
            return Err(ArchiveError::TooLarge);
        }
        let path = entry.path().map_err(tar_err)?.into_owned();
        if path.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return Err(ArchiveError::Unsafe(path.to_string_lossy().into_owned()));
        }
        let ty = entry.header().entry_type();
        if !ty.is_file() || entry.path_bytes().ends_with(b"/") {
            continue;
        }
        let Some(rel) = safe_rel(&path) else {
            return Err(ArchiveError::Unsafe(path.to_string_lossy().into_owned()));
        };
        let size = entry.size();
        if size > limits.max_file {
            return Err(ArchiveError::TooLarge);
        }
        total = total.saturating_add(size);
        if total > limits.max_total {
            return Err(ArchiveError::TooLarge);
        }
        visit(
            &rel,
            size,
            &mut Exact {
                inner: &mut entry,
                left: size,
            },
        )?;
    }
    Ok(())
}

/// A tar iteration error: a damaged archive, unless the disk itself failed.
fn tar_err(e: io::Error) -> ArchiveError {
    if e.raw_os_error().is_some() {
        ArchiveError::Io(e)
    } else if matches!(
        e.kind(),
        io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData
    ) {
        ArchiveError::from(e)
    } else {
        ArchiveError::Corrupt(e.to_string())
    }
}

/// A member's content, which must be there in full: a short read is an error (the `tar` crate
/// would otherwise end a truncated member quietly).
struct Exact<'a> {
    inner: &'a mut dyn Read,
    left: u64,
}

impl Read for Exact<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 || buf.is_empty() {
            return Ok(0);
        }
        let max = buf.len().min(self.left.min(usize::MAX as u64) as usize);
        let n = self.inner.read(&mut buf[..max])?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated archive member",
            ));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

fn ar_err(msg: &str) -> ArchiveError {
    ArchiveError::Corrupt(msg.to_string())
}

/// Opens the payload of a Debian package: parses the `ar` container, finds `data.tar[.xz|.gz]`
/// and returns it decompressed as a tar stream.
pub fn deb_data<R: Read + Send + 'static>(r: R) -> Result<Box<dyn Read + Send>, ArchiveError> {
    let mut r = BufReader::with_capacity(CHUNK, r);
    let mut magic = [0u8; 8];
    read_full(&mut r, &mut magic).map_err(|_| ar_err("not a Debian package"))?;
    if &magic != b"!<arch>\n" {
        return Err(ar_err("not a Debian package"));
    }
    loop {
        let mut h = [0u8; 60];
        let n = read_some(&mut r, &mut h)?;
        if n == 0 {
            return Err(ar_err("no data member in package"));
        }
        if n < 60 || &h[58..60] != b"`\n" {
            return Err(ar_err("bad package header"));
        }
        let name = String::from_utf8_lossy(&h[..16])
            .trim_end()
            .trim_end_matches('/')
            .to_string();
        let size: u64 = std::str::from_utf8(&h[48..58])
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .ok_or_else(|| ar_err("bad package member size"))?;
        if let Some(suffix) = name.strip_prefix("data.tar") {
            let body = r.take(size);
            return match suffix {
                "" => Ok(Box::new(body)),
                ".xz" => Ok(Box::new(xz_reader(body))),
                ".gz" => Ok(Box::new(gz_reader(body))),
                _ => Err(ar_err("unsupported package compression")),
            };
        }
        let skip = size + (size & 1);
        let copied = io::copy(&mut (&mut r).take(skip), &mut io::sink())?;
        if copied < size {
            return Err(ar_err("truncated package"));
        }
    }
}

fn read_full(r: &mut impl Read, buf: &mut [u8]) -> io::Result<()> {
    r.read_exact(buf)
}

/// Reads up to `buf.len()` bytes; fewer only at the end of the input.
pub(crate) fn read_some<R: Read + ?Sized>(r: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn xz(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        lzma_rs::xz_compress(&mut &data[..], &mut out).unwrap();
        out
    }

    pub fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    /// A file member with an arbitrary (even hostile) name.
    pub fn raw_entry(
        b: &mut tar::Builder<Vec<u8>>,
        name: &str,
        ty: tar::EntryType,
        link: Option<&str>,
        data: &[u8],
    ) {
        let mut h = tar::Header::new_gnu();
        {
            let g = h.as_gnu_mut().unwrap();
            g.name[..name.len()].copy_from_slice(name.as_bytes());
        }
        h.set_entry_type(ty);
        h.set_mode(0o644);
        h.set_size(data.len() as u64);
        if let Some(l) = link {
            h.set_link_name(l).unwrap();
        }
        h.set_cksum();
        b.append(&h, data).unwrap();
    }

    pub fn tar_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        for (n, d) in files {
            raw_entry(&mut b, n, tar::EntryType::Regular, None, d);
        }
        b.into_inner().unwrap()
    }

    /// A hand-built ar archive; names are used as given.
    pub fn ar_of(members: &[(&str, &[u8])]) -> Vec<u8> {
        let mut o = b"!<arch>\n".to_vec();
        for (n, d) in members {
            o.extend_from_slice(
                format!(
                    "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                    n,
                    0,
                    0,
                    0,
                    "100644",
                    d.len()
                )
                .as_bytes(),
            );
            o.extend_from_slice(d);
            if d.len() % 2 == 1 {
                o.push(b'\n');
            }
        }
        o
    }

    pub fn rng(seed: u64, n: usize) -> Vec<u8> {
        let mut s = seed | 1;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                (s >> 24) as u8
            })
            .collect()
    }

    fn visit_all(tar: &[u8], limits: &Limits) -> Result<Vec<(String, Vec<u8>)>, ArchiveError> {
        let mut seen = Vec::new();
        let cancel = AtomicBool::new(false);
        each_tar_file(tar, limits, &cancel, &mut |p, size, r| {
            let mut v = Vec::new();
            r.read_to_end(&mut v)?;
            assert_eq!(v.len() as u64, size);
            seen.push((p.to_string_lossy().into_owned(), v));
            Ok(())
        })?;
        Ok(seen)
    }

    #[test]
    fn safe_rel_cases() {
        assert_eq!(
            safe_rel(Path::new("a/b.txt")),
            Some(PathBuf::from("a/b.txt"))
        );
        assert_eq!(safe_rel(Path::new("./a/./b")), Some(PathBuf::from("a/b")));
        assert_eq!(safe_rel(Path::new("/etc/passwd")), None);
        assert_eq!(safe_rel(Path::new("../x")), None);
        assert_eq!(safe_rel(Path::new("a/../b")), None);
        assert_eq!(safe_rel(Path::new("a/..")), None);
        assert_eq!(safe_rel(Path::new("")), None);
        assert_eq!(safe_rel(Path::new(".")), None);
        assert_eq!(safe_rel(Path::new("./")), None);
        assert_eq!(safe_rel(Path::new("/")), None);
    }

    #[test]
    fn xz_round_trip_streams_large_data() {
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i / 7 % 251) as u8).collect();
        let mut r = xz_reader(std::io::Cursor::new(xz(&data)));
        let mut out = Vec::new();
        r.read_to_end(&mut out).unwrap();
        assert!(out == data);
    }

    #[test]
    fn xz_truncated_and_corrupt_are_errors() {
        let data = rng(7, 400_000);
        let good = xz(&data);
        let mut out = Vec::new();
        let e = xz_reader(std::io::Cursor::new(good[..good.len() / 2].to_vec()))
            .read_to_end(&mut out)
            .unwrap_err();
        assert!(
            matches!(
                e.kind(),
                io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData
            ),
            "{e:?}"
        );
        let mut bad = good.clone();
        for b in &mut bad[..8] {
            *b ^= 0x5a;
        }
        let mut out = Vec::new();
        assert!(xz_reader(std::io::Cursor::new(bad))
            .read_to_end(&mut out)
            .is_err());
        let mut out = Vec::new();
        assert!(
            xz_reader(std::io::Cursor::new(b"not xz at all, really".to_vec()))
                .read_to_end(&mut out)
                .is_err()
        );
        // The error converts to Corrupt.
        let e = xz_reader(std::io::Cursor::new(good[..good.len() / 2].to_vec()))
            .read_to_end(&mut Vec::new())
            .unwrap_err();
        assert!(matches!(ArchiveError::from(e), ArchiveError::Corrupt(_)));
    }

    #[test]
    fn dropping_an_xz_reader_early_is_fine() {
        let data = rng(3, 2_000_000);
        let mut r = xz_reader(std::io::Cursor::new(xz(&data)));
        let mut b = [0u8; 10];
        r.read_exact(&mut b).unwrap();
        drop(r);
    }

    #[test]
    fn gz_reader_reads_concatenated_members() {
        let mut g = gz(b"hello ");
        g.extend(gz(b"world"));
        let mut s = String::new();
        gz_reader(&g[..]).read_to_string(&mut s).unwrap();
        assert_eq!(s, "hello world");
    }

    #[test]
    fn tar_visits_regular_files_only() {
        let mut b = tar::Builder::new(Vec::new());
        raw_entry(&mut b, "./", tar::EntryType::Directory, None, b"");
        raw_entry(&mut b, "./d/", tar::EntryType::Directory, None, b"");
        raw_entry(&mut b, "./d/a.txt", tar::EntryType::Regular, None, b"AAA");
        raw_entry(
            &mut b,
            "d/link",
            tar::EntryType::Symlink,
            Some("/etc/passwd"),
            b"",
        );
        raw_entry(&mut b, "d/hard", tar::EntryType::Link, Some("d/a.txt"), b"");
        raw_entry(&mut b, "d/dev", tar::EntryType::Char, None, b"");
        raw_entry(&mut b, "d/fifo", tar::EntryType::Fifo, None, b"");
        // A long name goes through GNU long-name records.
        let long = format!("{}/file.txt", "x".repeat(150));
        let mut h = tar::Header::new_gnu();
        h.set_size(2);
        h.set_mode(0o644);
        b.append_data(&mut h, &long, &b"LL"[..]).unwrap();
        let t = b.into_inner().unwrap();
        let seen = visit_all(&t, &Limits::default()).unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0], ("d/a.txt".to_string(), b"AAA".to_vec()));
        assert_eq!(seen[1], (long, b"LL".to_vec()));
    }

    #[test]
    fn hostile_paths_condemn_the_archive() {
        for bad in ["../evil", "/etc/evil", "a/../../evil", "a/b/..", "x/../y"] {
            let t = tar_of(&[("ok.txt", b"fine"), (bad, b"evil")]);
            match visit_all(&t, &Limits::default()) {
                Err(ArchiveError::Unsafe(_)) => {}
                other => panic!("{bad}: {other:?}"),
            }
        }
        // Even as a symlink member's own name.
        let mut b = tar::Builder::new(Vec::new());
        raw_entry(&mut b, "../l", tar::EntryType::Symlink, Some("x"), b"");
        let t = b.into_inner().unwrap();
        assert!(matches!(
            visit_all(&t, &Limits::default()),
            Err(ArchiveError::Unsafe(_))
        ));
    }

    #[test]
    fn limits_are_enforced() {
        let t = tar_of(&[("a", &[1u8; 100]), ("b", &[2u8; 100])]);
        let lim = Limits {
            max_entries: 10,
            max_total: 1000,
            max_file: 50,
        };
        assert!(matches!(visit_all(&t, &lim), Err(ArchiveError::TooLarge)));
        let lim = Limits {
            max_entries: 10,
            max_total: 150,
            max_file: 1000,
        };
        assert!(matches!(visit_all(&t, &lim), Err(ArchiveError::TooLarge)));
        let lim = Limits {
            max_entries: 1,
            max_total: 1000,
            max_file: 1000,
        };
        assert!(matches!(visit_all(&t, &lim), Err(ArchiveError::TooLarge)));
        let lim = Limits {
            max_entries: 2,
            max_total: 200,
            max_file: 100,
        };
        assert_eq!(visit_all(&t, &lim).unwrap().len(), 2);
        // Many tiny members.
        let many: Vec<(String, &[u8])> = (0..50).map(|i| (format!("f{i}"), &b""[..])).collect();
        let refs: Vec<(&str, &[u8])> = many.iter().map(|(n, d)| (n.as_str(), *d)).collect();
        let t = tar_of(&refs);
        let lim = Limits {
            max_entries: 20,
            ..Limits::default()
        };
        assert!(matches!(visit_all(&t, &lim), Err(ArchiveError::TooLarge)));
    }

    #[test]
    fn truncated_tar_is_corrupt() {
        let t = tar_of(&[("a", &[9u8; 5000]), ("b", &[8u8; 5000])]);
        let cut = &t[..512 + 5120 + 512 + 1000];
        match visit_all(cut, &Limits::default()) {
            Err(ArchiveError::Corrupt(_)) => {}
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn visitor_errors_and_cancel_propagate() {
        let t = tar_of(&[("a", b"1"), ("b", b"2")]);
        let cancel = AtomicBool::new(false);
        let r = each_tar_file(&t[..], &Limits::default(), &cancel, &mut |_, _, _| {
            Err(ArchiveError::TooLarge)
        });
        assert!(matches!(r, Err(ArchiveError::TooLarge)));
        let cancel = AtomicBool::new(true);
        let r = each_tar_file(&t[..], &Limits::default(), &cancel, &mut |_, _, _| Ok(()));
        assert!(matches!(r, Err(ArchiveError::Cancelled)));
    }

    fn deb_files(deb: Vec<u8>) -> Result<Vec<(String, Vec<u8>)>, ArchiveError> {
        let s = deb_data(std::io::Cursor::new(deb))?;
        let cancel = AtomicBool::new(false);
        let mut seen = Vec::new();
        each_tar_file(s, &Limits::default(), &cancel, &mut |p, _, r| {
            let mut v = Vec::new();
            r.read_to_end(&mut v)?;
            seen.push((p.to_string_lossy().into_owned(), v));
            Ok(())
        })?;
        Ok(seen)
    }

    #[test]
    fn deb_data_formats() {
        let t = tar_of(&[("./usr/share/x", b"odd")]);
        let ctl = xz(&tar_of(&[("./control", b"Package: x\n")]));
        for (name, body) in [
            ("data.tar.xz", xz(&t)),
            ("data.tar.xz/", xz(&t)),
            ("data.tar.gz", gz(&t)),
            ("data.tar", t.clone()),
        ] {
            let deb = ar_of(&[
                ("debian-binary", b"2.0\n"),
                ("control.tar.xz", &ctl),
                (name, &body),
            ]);
            let got = deb_files(deb).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(
                got,
                vec![("usr/share/x".to_string(), b"odd".to_vec())],
                "{name}"
            );
        }
    }

    #[test]
    fn deb_problems() {
        let t = tar_of(&[("a", b"1")]);
        let deb = ar_of(&[("debian-binary", b"2.0\n"), ("data.tar.zst", &t)]);
        match deb_data(std::io::Cursor::new(deb)) {
            Err(ArchiveError::Corrupt(m)) => assert_eq!(m, "unsupported package compression"),
            other => panic!("{:?}", other.map(|_| ())),
        }
        let deb = ar_of(&[("debian-binary", b"2.0\n"), ("control.tar.gz", &gz(&t))]);
        assert!(matches!(
            deb_data(std::io::Cursor::new(deb)),
            Err(ArchiveError::Corrupt(_))
        ));
        assert!(matches!(
            deb_data(std::io::Cursor::new(b"garbage garbage garbage".to_vec())),
            Err(ArchiveError::Corrupt(_))
        ));
        let good = ar_of(&[
            ("debian-binary", b"2.0\n"),
            ("data.tar.xz", &xz(&rng(1, 100_000))),
        ]);
        // Cut in a member header, in a skipped member, and inside the data member.
        for cut in [8 + 30, 8 + 60 + 2, good.len() - 30_000] {
            let r = deb_data(std::io::Cursor::new(good[..cut].to_vec()));
            let failed = match r {
                Err(_) => true,
                Ok(mut s) => s.read_to_end(&mut Vec::new()).is_err(),
            };
            assert!(failed, "cut {cut}");
        }
    }
}
