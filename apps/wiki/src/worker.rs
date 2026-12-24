//! The background worker. The UI never blocks on the network: it hands the [`Worker`] a
//! [`Job`] and polls for [`Done`]. A download writes `<name>.zim.part`, goes on from where an
//! earlier try stopped, and becomes `<name>.zim` only when its checksum is right.

use std::cell::Cell;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::catalog::{self, Edition, Language};
use crate::net::{classify_text, NetError, Transport, UreqTransport, MAX_FEED};
use crate::store;

/// Room left free on the storage after a download.
pub const SPARE: u64 = 24 << 20;
/// Pages of the list asked for at most.
const MAX_PAGES: usize = 25;

/// How far a download is; shared with its thread.
#[derive(Debug, Default)]
pub struct Progress {
    got: AtomicU64,
    total: AtomicU64,
    cancel: AtomicBool,
    /// The file is all there and is being checked.
    checking: AtomicBool,
}

impl Progress {
    pub fn got(&self) -> u64 {
        self.got.load(Ordering::Relaxed)
    }
    pub fn total(&self) -> u64 {
        self.total.load(Ordering::Relaxed)
    }
    pub fn set(&self, got: u64, total: u64) {
        self.got.store(got, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    pub fn checking(&self) -> bool {
        self.checking.load(Ordering::Relaxed)
    }
    /// "312 MB of 1.2 GB"
    pub fn text(&self) -> String {
        format!(
            "{} of {}",
            store::size_text(self.got()),
            store::size_text(self.total())
        )
    }
    pub fn fraction(&self) -> f32 {
        if self.total() == 0 {
            0.0
        } else {
            (self.got() as f32 / self.total() as f32).clamp(0.0, 1.0)
        }
    }
}

#[derive(Debug)]
pub enum Job {
    /// The files of a project in a language.
    Editions {
        tag: u64,
        lang: String,
        project: String,
    },
    Languages,
    /// Download an edition into `dir`, whose storage holds files of at most `limit` bytes.
    Download {
        tag: u64,
        edition: Edition,
        dir: PathBuf,
        limit: u64,
        progress: Arc<Progress>,
    },
}

#[derive(Debug)]
pub enum Done {
    Editions(u64, Result<Vec<Edition>, NetError>),
    Languages(Option<Vec<Language>>),
    Download(u64, Result<PathBuf, NetError>),
}

/// The whole list for a language and a project, asked for page by page.
pub fn editions(t: &dyn Transport, lang: &str, project: &str) -> Result<Vec<Edition>, NetError> {
    let mut all: Vec<Edition> = Vec::new();
    for _ in 0..MAX_PAGES {
        let body = t.get(&catalog::entries_url(lang, project, all.len()), MAX_FEED)?;
        let (page, total) =
            catalog::parse_entries(&String::from_utf8_lossy(&body)).ok_or(NetError::NotCatalog)?;
        let n = page.len();
        // A server that ignores `start` sends the same page again: stop then.
        let fresh: Vec<Edition> = page
            .into_iter()
            .filter(|e| !all.iter().any(|a| a.url == e.url))
            .collect();
        let none = fresh.is_empty();
        all.extend(fresh);
        if none || n < catalog::PAGE / 2 || total.is_some_and(|t| all.len() >= t) {
            break;
        }
    }
    catalog::sort(&mut all);
    Ok(all)
}

pub fn part_path(dir: &Path, e: &Edition) -> PathBuf {
    dir.join(format!("{}.part", e.file_name()))
}

fn disk(e: std::io::Error) -> NetError {
    NetError::Disk(e.to_string())
}

fn hash_file(path: &Path, upto: u64, progress: &Progress) -> Result<Sha256, NetError> {
    let mut f = fs::File::open(path).map_err(disk)?.take(upto);
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 << 10];
    loop {
        if progress.cancelled() {
            return Err(NetError::Cancelled);
        }
        let n = f.read(&mut buf).map_err(disk)?;
        if n == 0 {
            return Ok(h);
        }
        h.update(&buf[..n]);
    }
}

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Where the file can be had: the address of the list (Kiwix's load balancer, which sends the
/// reader on to a mirror nearby), then Kiwix's own mirror in case that one is out of order.
pub fn sources(url: &str) -> Vec<String> {
    let mut v = vec![url.to_string()];
    for host in [
        "https://lb.download.kiwix.org/",
        "https://download.kiwix.org/",
    ] {
        if let Some(rest) = url.strip_prefix(host) {
            v.push(format!("https://mirror.download.kiwix.org/{rest}"));
        }
    }
    v
}

/// Whether another address is worth trying after this error.
fn elsewhere(e: &NetError) -> bool {
    !matches!(
        e,
        NetError::Offline
            | NetError::ClockNotSet
            | NetError::Cancelled
            | NetError::Disk(_)
            | NetError::NoSpace(..)
    )
}

/// What one request brought.
enum Step {
    /// The whole file is in the part.
    Whole(u64),
    /// The connection broke after bringing something: ask again from where the part ends.
    Again,
}

/// One request: the bytes from where the part ends, written to it.
fn fetch(
    t: &dyn Transport,
    url: &str,
    part: &Path,
    estimate: u64,
    limit: u64,
    progress: &Progress,
) -> Result<Step, NetError> {
    let have = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    let resp = t.open(url, have)?;
    let from = match (resp.status, have) {
        (200, _) => 0,
        (206, f) if f > 0 && resp.range_start == Some(f) => f,
        // Nothing after the part: it is the whole file (the check that follows tells).
        (416, f) if f > 0 => return Ok(Step::Whole(f)),
        (s, _) => return Err(NetError::Http(s)),
    };
    // The list rounds sizes; the server knows the real one.
    let size = resp.len.map(|l| from + l);
    if size.is_some_and(|s| s > limit) {
        return Err(NetError::TooLarge);
    }
    let total = size.unwrap_or(estimate.max(from));
    let mut file = if from > 0 {
        OpenOptions::new().append(true).open(part)
    } else {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(part)
    }
    .map_err(disk)?;
    let mut got = from;
    progress.set(got, total);
    let mut body = resp.body;
    let mut buf = vec![0u8; 128 << 10];
    loop {
        if progress.cancelled() {
            let _ = file.sync_all();
            return Err(NetError::Cancelled);
        }
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                let _ = file.sync_all();
                return if got > from {
                    Ok(Step::Again)
                } else {
                    Err(classify_text(&e.to_string()))
                };
            }
        };
        if got + n as u64 > size.unwrap_or(limit) {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(NetError::Damaged);
        }
        file.write_all(&buf[..n]).map_err(disk)?;
        got += n as u64;
        progress.set(got, total.max(got));
    }
    file.sync_all().map_err(disk)?;
    match size {
        Some(s) if got < s && got > from => Ok(Step::Again),
        Some(s) if got < s => Err(NetError::Other("the connection closed early".into())),
        None if got == 0 => Err(NetError::Other("the server sent nothing".into())),
        _ => Ok(Step::Whole(got)),
    }
}

/// How often a download that keeps breaking off is taken up again by itself.
const RETRIES: usize = 12;

/// Download `e` into `dir`, whose storage holds files of at most `limit` bytes. An earlier part is gone on with; network trouble and stopping
/// keep the part, a wrong checksum deletes it.
pub fn download(
    t: &dyn Transport,
    e: &Edition,
    dir: &Path,
    limit: u64,
    free: &dyn Fn(&Path) -> u64,
    progress: &Progress,
) -> Result<PathBuf, NetError> {
    fs::create_dir_all(dir).map_err(disk)?;
    let (part, dest) = (part_path(dir, e), dir.join(e.file_name()));
    if e.size > limit {
        return Err(NetError::TooLarge);
    }
    let have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    progress.set(have, e.size.max(have));
    let room = free(dir);
    let need = e.size.saturating_sub(have) + SPARE;
    if need > room {
        return Err(NetError::NoSpace(need - room, room));
    }
    let urls = sources(&e.url);
    // The checksum Kiwix publishes beside the file. Without one (the server has none, or
    // cannot be asked now) the file's own structure is what is checked.
    let want = urls.iter().find_map(|u| {
        t.get(&format!("{u}.sha256"), 4096)
            .ok()
            .and_then(|b| catalog::parse_sha256(&String::from_utf8_lossy(&b)))
    });
    let (mut at, mut tries) = (0, 0);
    let size = loop {
        match fetch(t, &urls[at], &part, e.size, limit, progress) {
            Ok(Step::Whole(size)) => break size,
            Ok(Step::Again) if tries < RETRIES => {
                tries += 1;
                t.pause();
            }
            Ok(Step::Again) => {
                return Err(NetError::Other("the connection kept breaking off".into()))
            }
            Err(err) if at + 1 < urls.len() && elsewhere(&err) => at += 1,
            Err(err) => return Err(err),
        }
        if progress.cancelled() {
            return Err(NetError::Cancelled);
        }
    };
    progress.set(size, size);
    progress.checking.store(true, Ordering::Relaxed);
    let good = match &want {
        Some(w) => hex(hash_file(&part, size, progress)?) == *w,
        None => crate::zim::Zim::open(&part).is_ok(),
    };
    if !good {
        let _ = fs::remove_file(&part);
        return Err(NetError::Damaged);
    }
    fs::rename(&part, &dest).map_err(disk)?;
    Ok(dest)
}

/// Runs jobs on background threads. Used from the UI thread only; cheap to poll.
pub struct Worker {
    transport: Arc<dyn Transport>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    pending: Cell<usize>,
    /// Free bytes on the storage holding a path (the tests make the disk small).
    pub free: Arc<dyn Fn(&Path) -> u64 + Send + Sync>,
}

impl Worker {
    pub fn new(transport: Arc<dyn Transport>) -> Worker {
        let (tx, rx) = channel();
        Worker {
            transport,
            tx,
            rx,
            pending: Cell::new(0),
            free: Arc::new(|p| store::free_space(p).unwrap_or(u64::MAX)),
        }
    }

    pub fn system() -> Worker {
        Worker::new(Arc::new(UreqTransport::default()))
    }

    pub fn request(&self, job: Job) {
        let (t, tx, free) = (self.transport.clone(), self.tx.clone(), self.free.clone());
        let no_thread = || NetError::Other("no thread".into());
        let failed = match &job {
            Job::Editions { tag, .. } => Done::Editions(*tag, Err(no_thread())),
            Job::Languages => Done::Languages(None),
            Job::Download { tag, .. } => Done::Download(*tag, Err(no_thread())),
        };
        self.pending.set(self.pending.get() + 1);
        let work = move || {
            let t = t.as_ref();
            let done = match job {
                Job::Editions { tag, lang, project } => {
                    Done::Editions(tag, editions(t, &lang, &project))
                }
                Job::Languages => Done::Languages(
                    t.get(&catalog::languages_url(), MAX_FEED)
                        .ok()
                        .and_then(|b| catalog::parse_languages(&String::from_utf8_lossy(&b))),
                ),
                Job::Download {
                    tag,
                    edition,
                    dir,
                    limit,
                    progress,
                } => Done::Download(
                    tag,
                    download(t, &edition, &dir, limit, &|p| free(p), &progress),
                ),
            };
            let _ = tx.send(done);
        };
        if std::thread::Builder::new()
            .name("wiki-net".into())
            .spawn(work)
            .is_err()
        {
            let _ = self.tx.send(failed);
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.get() > 0
    }

    /// Finished jobs. With `wait`, blocks up to that long for the first one while jobs run.
    pub fn poll(&self, wait: Option<Duration>) -> Vec<Done> {
        let mut out = Vec::new();
        if let (Some(w), true) = (wait, self.busy()) {
            out.extend(self.rx.recv_timeout(w).ok());
        }
        out.extend(self.rx.try_iter());
        self.pending
            .set(self.pending.get().saturating_sub(out.len()));
        out
    }
}
