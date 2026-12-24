//! Session, progress and peer data for the UI. Everything here is plain data behind a shared handle;
//! the UI polls [`State::revision`] and reads [`State::sessions`] / [`State::peers`].

use crate::model::{DeviceInfo, FileMeta};
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Receive,
    Send,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileStatus {
    Pending,
    Transferring,
    Done,
    Failed(String),
    /// Not accepted by the receiving user.
    Skipped,
}

impl FileStatus {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            FileStatus::Done | FileStatus::Failed(_) | FileStatus::Skipped
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionStatus {
    /// Receive: offer shown to the user, no answer yet. Send: waiting for the peer to accept.
    WaitingForDecision,
    Active,
    Finished,
    Declined,
    Cancelled,
    Failed(String),
}

impl SessionStatus {
    pub fn is_over(&self) -> bool {
        !matches!(
            self,
            SessionStatus::WaitingForDecision | SessionStatus::Active
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileProgress {
    pub id: String,
    /// Sanitized name (receive) or the original name (send).
    pub name: String,
    pub size: u64,
    pub transferred: u64,
    pub status: FileStatus,
    /// Receive: final path once done. Send: source path.
    pub path: Option<PathBuf>,
}

impl FileProgress {
    pub fn fraction(&self) -> f32 {
        if self.size == 0 {
            if self.status == FileStatus::Done {
                1.0
            } else {
                0.0
            }
        } else {
            (self.transferred as f32 / self.size as f32).min(1.0)
        }
    }
}

#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub direction: Direction,
    pub peer_alias: String,
    pub peer_ip: Option<IpAddr>,
    pub files: Vec<FileProgress>,
    pub status: SessionStatus,
}

impl Session {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
    pub fn transferred_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.transferred).sum()
    }
    pub fn fraction(&self) -> f32 {
        let t = self.total_bytes();
        if t == 0 {
            0.0
        } else {
            self.transferred_bytes() as f32 / t as f32
        }
    }
    pub fn files_done(&self) -> usize {
        self.files
            .iter()
            .filter(|f| f.status == FileStatus::Done)
            .count()
    }
}

#[derive(Debug, Clone)]
pub struct Peer {
    pub info: DeviceInfo,
    pub ip: IpAddr,
    pub seen: Instant,
}

impl Peer {
    pub fn port(&self) -> u16 {
        self.info.port.unwrap_or(crate::DEFAULT_PORT)
    }
}

/// What the receiving user is asked to decide.
#[derive(Debug, Clone)]
pub struct Offer {
    pub session_id: String,
    pub from: DeviceInfo,
    pub ip: IpAddr,
    /// Files with their metadata as offered (names unsanitized; see `Session` for display names).
    pub files: Vec<FileMeta>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    AcceptAll,
    /// Accept only these file ids (others are skipped).
    AcceptOnly(Vec<String>),
    Decline,
}

#[derive(Default)]
struct Inner {
    sessions: Vec<Session>,
    peers: Vec<Peer>,
}

/// Shared handle (cheap to clone).
#[derive(Clone, Default)]
pub struct State {
    inner: Arc<Mutex<Inner>>,
    rev: Arc<AtomicU64>,
}

impl State {
    pub fn new() -> State {
        State::default()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn bump(&self) {
        self.rev.fetch_add(1, Ordering::Relaxed);
    }

    /// Increases on every change.
    pub fn revision(&self) -> u64 {
        self.rev.load(Ordering::Relaxed)
    }

    pub fn sessions(&self) -> Vec<Session> {
        self.lock().sessions.clone()
    }

    pub fn session(&self, id: &str) -> Option<Session> {
        self.lock().sessions.iter().find(|s| s.id == id).cloned()
    }

    /// Peers sorted by alias.
    pub fn peers(&self) -> Vec<Peer> {
        let mut v = self.lock().peers.clone();
        v.sort_by_key(|p| p.info.alias.to_lowercase());
        v
    }

    pub fn clear_peers(&self) {
        self.lock().peers.clear();
        self.bump();
    }

    pub(crate) fn upsert_peer(&self, info: DeviceInfo, ip: IpAddr) {
        let mut g = self.lock();
        let seen = Instant::now();
        match g
            .peers
            .iter_mut()
            .find(|p| p.info.fingerprint == info.fingerprint)
        {
            Some(p) => {
                p.info = info;
                p.ip = ip;
                p.seen = seen;
            }
            None => g.peers.push(Peer { info, ip, seen }),
        }
        drop(g);
        self.bump();
    }

    pub(crate) fn add_session(&self, s: Session) {
        let mut g = self.lock();
        g.sessions.retain(|o| o.id != s.id);
        g.sessions.push(s);
        // Keep the history short.
        let over: Vec<usize> = g
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| s.status.is_over())
            .map(|(i, _)| i)
            .collect();
        if over.len() > 20 {
            for i in over.iter().take(over.len() - 20).rev() {
                g.sessions.remove(*i);
            }
        }
        drop(g);
        self.bump();
    }

    /// Run `f` on a session (if present) and bump the revision.
    pub(crate) fn with_session<T>(&self, id: &str, f: impl FnOnce(&mut Session) -> T) -> Option<T> {
        let mut g = self.lock();
        let r = g.sessions.iter_mut().find(|s| s.id == id).map(f);
        drop(g);
        if r.is_some() {
            self.bump();
        }
        r
    }

    pub(crate) fn set_status(&self, id: &str, st: SessionStatus) {
        self.with_session(id, |s| s.status = st);
    }

    /// Update a session's file progress; no-op once the session is over.
    pub(crate) fn file_progress(
        &self,
        id: &str,
        file_id: &str,
        transferred: u64,
        status: FileStatus,
    ) {
        self.with_session(id, |s| {
            if let Some(f) = s.files.iter_mut().find(|f| f.id == file_id) {
                f.transferred = transferred;
                f.status = status;
            }
        });
    }

    /// Mark the session Finished/Failed once no file is pending or transferring.
    pub(crate) fn settle(&self, id: &str) {
        self.with_session(id, |s| {
            if s.status == SessionStatus::Active && s.files.iter().all(|f| f.status.is_terminal()) {
                let failed = s
                    .files
                    .iter()
                    .filter(|f| matches!(f.status, FileStatus::Failed(_)))
                    .count();
                s.status = if failed > 0 {
                    SessionStatus::Failed(format!("{failed} file(s) failed"))
                } else {
                    SessionStatus::Finished
                };
            }
        });
    }
}
