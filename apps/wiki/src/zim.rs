//! Reader for ZIM archives (the openZIM file format, major versions 5 and 6): the header, the
//! directory entries, clusters (stored, xz or zstd) and the title index. Nothing is kept in
//! memory but the header, the MIME list and the last few clusters, so a file of several
//! gigabytes opens at once; every lookup is a binary search with a few small reads.
//!
//! Two layouts of the directory exist. The old one puts articles in namespace `A`, pictures in
//! `I`, metadata in `M`. The new one (6.1 and later) puts all content in `C`. [`Zim::lookup`]
//! hides the difference behind one kind of path: `A/Paris` in an old file, `Paris` in a new
//! one, which is also what the relative links inside the articles resolve to.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::rc::Rc;

const MAGIC: u32 = 0x044d_495a;
const NONE: u32 = u32::MAX;
const MIME_REDIRECT: u16 = 0xffff;
/// Largest cluster taken apart in memory.
const MAX_CLUSTER: u64 = 192 << 20;
/// Clusters kept after use: an article, its pictures and the title listing.
const KEPT: usize = 3;
/// A redirect chain longer than this is a loop.
const MAX_HOPS: usize = 8;

#[derive(Debug)]
pub enum ZimError {
    Io(io::Error),
    /// Not a ZIM file, or one this reader does not know.
    Format(&'static str),
}

impl From<io::Error> for ZimError {
    fn from(e: io::Error) -> Self {
        ZimError::Io(e)
    }
}

impl std::fmt::Display for ZimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZimError::Io(e) => write!(f, "{e}"),
            ZimError::Format(s) => f.write_str(s),
        }
    }
}

type Res<T> = Result<T, ZimError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Blob `blob` of cluster `cluster`.
    Content { cluster: u32, blob: u32 },
    /// Another entry, by index.
    Redirect(u32),
    /// A deleted entry or a link target (not used by current files).
    Other,
}

/// A directory entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub index: u32,
    pub ns: u8,
    pub path: String,
    pub title: String,
    pub mime: u16,
    pub kind: Kind,
}

/// A title found by [`Zim::suggest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub index: u32,
    pub title: String,
}

/// Where the titles in order are.
enum Titles {
    /// `count` u32 entry indexes at `pos` in the file.
    File {
        pos: u64,
        count: u32,
    },
    Mem(Vec<u8>),
    None,
}

struct Cluster {
    data: Vec<u8>,
    wide: bool,
}

pub struct Zim {
    file: File,
    len: u64,
    pub major: u16,
    pub minor: u16,
    entries: u32,
    clusters: u32,
    path_ptr: u64,
    cluster_ptr: u64,
    main: u32,
    mimes: Vec<String>,
    /// All content in namespace `C`.
    new_ns: bool,
    titles: Titles,
    /// Whether `titles` lists front articles only (else everything, to be cut to a namespace).
    front_only: bool,
    kept: RefCell<Vec<(u32, Rc<Cluster>)>>,
}

/// Reads a file from a position on, for the decoders.
struct At<'a> {
    file: &'a File,
    pos: u64,
}

impl Read for At<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read_at(buf, self.pos)?;
        self.pos += n as u64;
        Ok(n)
    }
}

fn u16le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
fn u64le(b: &[u8]) -> u64 {
    u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

impl Zim {
    pub fn open(path: &Path) -> Res<Zim> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut h = [0u8; 80];
        file.read_exact_at(&mut h, 0)
            .map_err(|_| ZimError::Format("too short to be a ZIM file"))?;
        if u32le(&h) != MAGIC {
            return Err(ZimError::Format("not a ZIM file"));
        }
        let (major, minor) = (u16le(&h[4..]), u16le(&h[6..]));
        if !(5..=6).contains(&major) {
            return Err(ZimError::Format("a ZIM version this app does not read"));
        }
        let (entries, clusters) = (u32le(&h[24..]), u32le(&h[28..]));
        let (path_ptr, title_ptr, cluster_ptr, mime_pos) = (
            u64le(&h[32..]),
            u64le(&h[40..]),
            u64le(&h[48..]),
            u64le(&h[56..]),
        );
        let main = u32le(&h[64..]);
        if path_ptr.saturating_add(entries as u64 * 8) > len
            || cluster_ptr.saturating_add(clusters as u64 * 8) > len
            || mime_pos >= len
        {
            return Err(ZimError::Format(
                "the file is cut short (an unfinished download?)",
            ));
        }
        // The MIME list: zero-terminated names up to an empty one. It ends where the first
        // directory entry or list begins, which is never far.
        let mut raw = vec![0u8; (len - mime_pos).min(16 << 10) as usize];
        file.read_exact_at(&mut raw, mime_pos)?;
        let mut mimes = Vec::new();
        for part in raw.split(|b| *b == 0) {
            if part.is_empty() {
                break;
            }
            mimes.push(String::from_utf8_lossy(part).into_owned());
        }
        let mut zim = Zim {
            file,
            len,
            major,
            minor,
            entries,
            clusters,
            path_ptr,
            cluster_ptr,
            main,
            mimes,
            new_ns: major == 6 && minor >= 1,
            titles: Titles::None,
            front_only: false,
            kept: RefCell::new(Vec::new()),
        };
        zim.titles = zim.find_titles(title_ptr);
        Ok(zim)
    }

    /// The best title index the file has: the listing of front articles, else the list of
    /// all entries by title from the header, else the listing of all content.
    fn find_titles(&mut self, title_ptr: u64) -> Titles {
        if self.new_ns {
            if let Some(t) = self.listing("listing/titleOrdered/v1") {
                self.front_only = true;
                return t;
            }
        }
        if title_ptr != 0
            && title_ptr != u64::MAX
            && title_ptr.saturating_add(self.entries as u64 * 4) <= self.len
        {
            return Titles::File {
                pos: title_ptr,
                count: self.entries,
            };
        }
        self.listing("listing/titleOrdered/v0")
            .unwrap_or(Titles::None)
    }

    fn listing(&self, path: &str) -> Option<Titles> {
        let e = self.find(b'X', path)?;
        let Kind::Content { cluster, blob } = e.kind else {
            return None;
        };
        match self.stored_blob(cluster, blob).ok()? {
            Some((pos, len)) => Some(Titles::File {
                pos,
                count: (len / 4) as u32,
            }),
            None => self.read(&e).ok().map(Titles::Mem),
        }
    }

    pub fn entry_count(&self) -> u32 {
        self.entries
    }

    /// Whether content paths carry no namespace letter.
    pub fn new_namespaces(&self) -> bool {
        self.new_ns
    }

    pub fn mime(&self, e: &Entry) -> &str {
        self.mimes.get(e.mime as usize).map_or("", String::as_str)
    }

    pub fn is_article(&self, e: &Entry) -> bool {
        self.mime(e).starts_with("text/html")
    }

    fn bytes(&self, pos: u64, n: usize) -> Res<Vec<u8>> {
        if pos.saturating_add(n as u64) > self.len {
            return Err(ZimError::Format(
                "the file is cut short (an unfinished download?)",
            ));
        }
        let mut b = vec![0u8; n];
        self.file.read_exact_at(&mut b, pos)?;
        Ok(b)
    }

    /// The entry with this index in path order.
    pub fn entry(&self, index: u32) -> Res<Entry> {
        if index >= self.entries {
            return Err(ZimError::Format("no such entry"));
        }
        let pos = u64le(&self.bytes(self.path_ptr + index as u64 * 8, 8)?);
        // Fixed part, then two zero-terminated strings: read a piece and more if they are long.
        let mut want = 320usize;
        loop {
            let take = want.min(self.len.saturating_sub(pos) as usize);
            let b = self.bytes(pos, take)?;
            if b.len() < 12 {
                return Err(ZimError::Format("a broken directory entry"));
            }
            let mime = u16le(&b);
            let ns = b[3];
            let (kind, at) = match mime {
                MIME_REDIRECT => (Kind::Redirect(u32le(&b[8..])), 12),
                0xfffd | 0xfffe => (Kind::Other, 8),
                _ if b.len() >= 16 => (
                    Kind::Content {
                        cluster: u32le(&b[8..]),
                        blob: u32le(&b[12..]),
                    },
                    16,
                ),
                _ => return Err(ZimError::Format("a broken directory entry")),
            };
            let rest = &b[at.min(b.len())..];
            let mut parts = rest.splitn(3, |c| *c == 0);
            if let (Some(p), Some(t), Some(_)) = (parts.next(), parts.next(), parts.next()) {
                let path = String::from_utf8_lossy(p).into_owned();
                let title = if t.is_empty() {
                    path.clone()
                } else {
                    String::from_utf8_lossy(t).into_owned()
                };
                return Ok(Entry {
                    index,
                    ns,
                    path,
                    title,
                    mime,
                    kind,
                });
            }
            if take < want || want >= 64 << 10 {
                return Err(ZimError::Format("a broken directory entry"));
            }
            want *= 8;
        }
    }

    /// The entry with this namespace and path (binary search in path order).
    pub fn find(&self, ns: u8, path: &str) -> Option<Entry> {
        let (mut lo, mut hi) = (0u32, self.entries);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let e = self.entry(mid).ok()?;
            match (e.ns, e.path.as_bytes()).cmp(&(ns, path.as_bytes())) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(e),
            }
        }
        None
    }

    /// The path links use for an entry: `A/Paris` in an old file, `Paris` in a new one.
    pub fn content_path(&self, e: &Entry) -> String {
        if self.new_ns {
            e.path.clone()
        } else {
            format!("{}/{}", e.ns as char, e.path)
        }
    }

    /// The entry at a content path (see [`Zim::content_path`]), redirects not followed.
    pub fn lookup(&self, path: &str) -> Option<Entry> {
        if self.new_ns {
            return self.find(b'C', path);
        }
        let b = path.as_bytes();
        if b.len() > 2 && b[1] == b'/' {
            if let Some(e) = self.find(b[0], &path[2..]) {
                return Some(e);
            }
        }
        self.find(b'A', path)
    }

    /// Follow redirects to the entry that has content.
    pub fn resolve(&self, e: Entry) -> Option<Entry> {
        let mut e = e;
        for _ in 0..MAX_HOPS {
            match e.kind {
                Kind::Content { .. } => return Some(e),
                Kind::Redirect(to) => e = self.entry(to).ok()?,
                Kind::Other => return None,
            }
        }
        None
    }

    /// The page the file opens with.
    pub fn main_page(&self) -> Option<Entry> {
        let e = if self.main != NONE {
            self.entry(self.main).ok()
        } else {
            None
        };
        e.or_else(|| self.find(b'W', "mainPage"))
            .and_then(|e| self.resolve(e))
    }

    /// A metadata value (`Title`, `Description`, `Language`, `Date`, `Name`, `Flavour`, ...).
    pub fn metadata(&self, name: &str) -> Option<String> {
        let e = self.resolve(self.find(b'M', name)?)?;
        let b = self.read(&e).ok()?;
        Some(String::from_utf8_lossy(&b).trim().to_string()).filter(|s| !s.is_empty())
    }

    /// The number of articles, as the file's own counter has it.
    pub fn article_count(&self) -> Option<u64> {
        let c = self.metadata("Counter")?;
        c.split(';')
            .find_map(|kv| kv.trim().strip_prefix("text/html=")?.trim().parse().ok())
    }

    // ---------------------------------------------------------------- clusters

    fn cluster_pos(&self, cluster: u32) -> Res<u64> {
        if cluster >= self.clusters {
            return Err(ZimError::Format("no such cluster"));
        }
        let pos = u64le(&self.bytes(self.cluster_ptr + cluster as u64 * 8, 8)?);
        if pos >= self.len {
            return Err(ZimError::Format(
                "the file is cut short (an unfinished download?)",
            ));
        }
        Ok(pos)
    }

    /// Where a blob lies in the file when its cluster is stored as it is: (position, length).
    fn stored_blob(&self, cluster: u32, blob: u32) -> Res<Option<(u64, u64)>> {
        let pos = self.cluster_pos(cluster)?;
        let info = self.bytes(pos, 1)?[0];
        if info & 0x0f > 1 {
            return Ok(None);
        }
        let size = if info & 0x10 != 0 { 8u64 } else { 4 };
        let base = pos + 1;
        let off = |b: &[u8]| if size == 8 { u64le(b) } else { u32le(b) as u64 };
        let count = off(&self.bytes(base, size as usize)?) / size;
        if blob as u64 + 1 >= count {
            return Err(ZimError::Format("no such blob"));
        }
        let two = self.bytes(base + blob as u64 * size, 2 * size as usize)?;
        let (a, b) = (off(&two), off(&two[size as usize..]));
        if b < a || base.saturating_add(b) > self.len {
            return Err(ZimError::Format("a broken cluster"));
        }
        Ok(Some((base + a, b - a)))
    }

    fn cluster(&self, cluster: u32) -> Res<Rc<Cluster>> {
        let at = self.kept.borrow().iter().position(|(n, _)| *n == cluster);
        if let Some(i) = at {
            let mut kept = self.kept.borrow_mut();
            let hit = kept.remove(i);
            kept.push(hit.clone());
            return Ok(hit.1);
        }
        let pos = self.cluster_pos(cluster)?;
        let info = self.bytes(pos, 1)?[0];
        let from = BufReader::with_capacity(
            64 << 10,
            At {
                file: &self.file,
                pos: pos + 1,
            },
        );
        let mut data = Vec::new();
        const BROKEN: ZimError =
            ZimError::Format("a cluster could not be unpacked (a damaged file?)");
        match info & 0x0f {
            4 => {
                // An xz stream does not say where it ends to this decoder: give it the
                // cluster's bytes only, up to whatever comes next in the file.
                let mut ends = vec![self.len, self.path_ptr, self.cluster_ptr];
                if cluster + 1 < self.clusters {
                    ends.push(self.cluster_pos(cluster + 1)?);
                }
                let end = ends
                    .into_iter()
                    .filter(|e| *e > pos)
                    .min()
                    .unwrap_or(self.len);
                let mut from = from.take(end - pos - 1);
                lzma_rs::xz_decompress(
                    &mut from,
                    &mut Limited {
                        out: &mut data,
                        room: MAX_CLUSTER,
                    },
                )
                .map_err(|_| BROKEN)?;
            }
            5 => {
                let d = ruzstd::decoding::StreamingDecoder::new(from).map_err(|_| BROKEN)?;
                d.take(MAX_CLUSTER)
                    .read_to_end(&mut data)
                    .map_err(|_| BROKEN)?;
            }
            _ => {
                return Err(ZimError::Format(
                    "a kind of compression this app does not read",
                ))
            }
        }
        let c = Rc::new(Cluster {
            data,
            wide: info & 0x10 != 0,
        });
        let mut kept = self.kept.borrow_mut();
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push((cluster, c.clone()));
        Ok(c)
    }

    /// The content of an entry (which must not be a redirect: [`Zim::resolve`] first).
    pub fn read(&self, e: &Entry) -> Res<Vec<u8>> {
        let Kind::Content { cluster, blob } = e.kind else {
            return Err(ZimError::Format("an entry without content"));
        };
        if let Some((pos, len)) = self.stored_blob(cluster, blob)? {
            if len > MAX_CLUSTER {
                return Err(ZimError::Format("too large to show"));
            }
            return self.bytes(pos, len as usize);
        }
        let c = self.cluster(cluster)?;
        let size = if c.wide { 8usize } else { 4 };
        let off = |i: usize| -> Option<usize> {
            let b = c.data.get(i * size..(i + 1) * size)?;
            Some(if c.wide {
                u64le(b) as usize
            } else {
                u32le(b) as usize
            })
        };
        match (off(blob as usize), off(blob as usize + 1)) {
            (Some(a), Some(b)) if a <= b && b <= c.data.len() => Ok(c.data[a..b].to_vec()),
            _ => Err(ZimError::Format("no such blob")),
        }
    }

    // ---------------------------------------------------------------- titles

    fn title_count(&self) -> u32 {
        match &self.titles {
            Titles::File { count, .. } => *count,
            Titles::Mem(v) => (v.len() / 4) as u32,
            Titles::None => 0,
        }
    }

    /// The entry index at place `i` of the title order.
    fn title_at(&self, i: u32) -> Option<u32> {
        match &self.titles {
            Titles::File { pos, .. } => self.bytes(pos + i as u64 * 4, 4).ok().map(|b| u32le(&b)),
            Titles::Mem(v) => v.get(i as usize * 4..i as usize * 4 + 4).map(u32le),
            Titles::None => None,
        }
    }

    fn article_ns(&self) -> u8 {
        if self.new_ns {
            b'C'
        } else {
            b'A'
        }
    }

    /// First place in the title order whose (namespace, title) is not below the given one.
    fn title_bound(&self, ns: u8, title: &[u8]) -> u32 {
        let (mut lo, mut hi) = (0u32, self.title_count());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let below = self
                .title_at(mid)
                .and_then(|i| self.entry(i).ok())
                .is_some_and(|e| (e.ns, e.title.as_bytes()) < (ns, title));
            if below {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// Titles that begin with `prefix`, in order, at most `max`. Titles are kept as written
    /// ("Paris", "iPhone"), so what was typed is also tried with a capital first letter, with
    /// every word capitalised, in small letters and in capitals.
    pub fn suggest(&self, prefix: &str, max: usize) -> Vec<Hit> {
        let p = prefix.trim();
        if p.is_empty() || max == 0 {
            return Vec::new();
        }
        let cap = |s: &str| {
            let mut c = s.chars();
            c.next()
                .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
        };
        let words = p.split(' ').map(cap).collect::<Vec<_>>().join(" ");
        let mut tried: Vec<String> = Vec::new();
        for v in [
            p.to_string(),
            cap(p),
            cap(&p.to_lowercase()),
            words,
            p.to_lowercase(),
            p.to_uppercase(),
        ] {
            if !tried.contains(&v) {
                tried.push(v);
            }
        }
        let ns = self.article_ns();
        let mut out: Vec<Hit> = Vec::new();
        for v in &tried {
            let mut i = self.title_bound(ns, v.as_bytes());
            while out.len() < max && i < self.title_count() {
                let Some(e) = self.title_at(i).and_then(|n| self.entry(n).ok()) else {
                    break;
                };
                if e.ns != ns || !e.title.starts_with(v.as_str()) {
                    break;
                }
                let article =
                    self.front_only || matches!(e.kind, Kind::Redirect(_)) || self.is_article(&e);
                if article && !out.iter().any(|h| h.index == e.index) {
                    out.push(Hit {
                        index: e.index,
                        title: e.title,
                    });
                }
                i += 1;
            }
            if out.len() >= max {
                break;
            }
        }
        out
    }

    /// An article picked by `seed`: any of the front articles when the file lists them.
    pub fn random(&self, seed: u64) -> Option<Entry> {
        let ns = self.article_ns();
        let (lo, hi) = if self.front_only {
            (0, self.title_count())
        } else {
            (self.title_bound(ns, b""), self.title_bound(ns + 1, b""))
        };
        if hi <= lo {
            return None;
        }
        let mut s = seed;
        for _ in 0..24 {
            // xorshift: the next of a few tries when a pick is not an article.
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let i = lo + (s % (hi - lo) as u64) as u32;
            let Some(e) = self.title_at(i).and_then(|n| self.entry(n).ok()) else {
                continue;
            };
            if matches!(e.kind, Kind::Content { .. }) && self.is_article(&e) {
                return Some(e);
            }
        }
        None
    }
}

/// A writer that refuses to grow past a limit (a damaged xz stream must not fill the memory).
struct Limited<'a> {
    out: &'a mut Vec<u8>,
    room: u64,
}

impl io::Write for Limited<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if b.len() as u64 > self.room {
            return Err(io::Error::other("too large"));
        }
        self.room -= b.len() as u64;
        self.out.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
