//! Shared test helpers: the fake server, instant-sleep transports and a sync fixture.
#![allow(dead_code)]

pub mod fake_caldav;
pub mod tls;

use rosie_calendar::caldav::cache::Cache;
use rosie_calendar::caldav::http::{
    HttpConfig, NetError, Req, Resp, Secret, Transport, UreqTransport,
};
use rosie_calendar::caldav::session::Session;
use rosie_calendar::caldav::sync::{sync_calendar, SyncConfig, SyncReport, Target};
use rosie_calendar::caldav::util::unix_from_civil;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use fake_caldav::*;

/// The fixed "now" of the tests: 2026-12-10 12:00 UTC. The default window is then
/// 2026-11-10 .. 2027-12-05.
pub fn now() -> i64 {
    unix_from_civil(2026, 12, 10, 12, 0, 0)
}

pub type Sleeps = Arc<Mutex<Vec<Duration>>>;

/// A ureq transport whose backoff sleeps are recorded instead of slept.
pub fn ureq_transport(allow_http: bool) -> (Arc<dyn Transport>, Sleeps) {
    let sleeps: Sleeps = Arc::new(Mutex::new(vec![]));
    let s2 = sleeps.clone();
    let mut cfg = HttpConfig::new(allow_http);
    cfg.sleep = Arc::new(move |d| s2.lock().unwrap().push(d));
    (Arc::new(UreqTransport::new(cfg)), sleeps)
}

pub fn session_as(user: &str, pass: &str, allow_http: bool) -> (Session, Sleeps) {
    let (t, sleeps) = ureq_transport(allow_http);
    (Session::new(t, user, Secret::new(pass), allow_http), sleeps)
}

/// Logged in as alice, http allowed.
pub fn session() -> (Session, Sleeps) {
    session_as(USER, PASS, true)
}

/// A transport that never reaches the network.
pub struct FailingTransport(pub NetError);

impl Transport for FailingTransport {
    fn request(&self, _: &Req) -> Result<Resp, NetError> {
        Err(self.0.clone())
    }
}

/// Fake server + cache + session for one calendar (`personal`).
pub struct Env {
    pub dir: tempfile::TempDir,
    pub fake: Fake,
    pub cache: Mutex<Cache>,
    pub session: Session,
    pub sleeps: Sleeps,
    pub target: Target,
    pub conflict_dir: PathBuf,
    pub now: i64,
    pub months: (u32, u32),
}

impl Env {
    pub fn new() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::start();
        let cache = Mutex::new(Cache::load(&dir.path().join("cache")).unwrap());
        let (session, sleeps) = session();
        let target = Target {
            url: fake.cal_url(),
            name: "Personal".into(),
        };
        let conflict_dir = dir.path().join("local");
        Env {
            dir,
            fake,
            cache,
            session,
            sleeps,
            target,
            conflict_dir,
            now: now(),
            months: (1, 12),
        }
    }

    pub fn cfg(&self) -> SyncConfig {
        SyncConfig {
            conflict_dir: self.conflict_dir.clone(),
            months_back: self.months.0,
            months_forward: self.months.1,
            now: self.now,
        }
    }

    pub fn sync(&self) -> SyncReport {
        sync_calendar(&self.session, &self.cache, &self.target, &self.cfg())
    }

    pub fn sync_with(&self, s: &Session) -> SyncReport {
        sync_calendar(s, &self.cache, &self.target, &self.cfg())
    }

    /// Summaries of the cached events, sorted.
    pub fn summaries(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .cache
            .lock()
            .unwrap()
            .events_snapshot()
            .1
            .iter()
            .map(|e| e.summary.clone())
            .collect();
        v.sort();
        v
    }

    /// Summaries of the conflict notes written so far, sorted.
    pub fn notes(&self) -> Vec<String> {
        let mut v = vec![];
        if let Ok(rd) = std::fs::read_dir(&self.conflict_dir) {
            for e in rd.flatten() {
                let cal = rosie_calendar::event::Calendar::parse(
                    &std::fs::read_to_string(e.path()).unwrap(),
                )
                .unwrap();
                v.extend(cal.events().map(|ev| ev.summary.clone()));
            }
        }
        v.sort();
        v
    }

    pub fn note_events(&self) -> Vec<rosie_calendar::event::Event> {
        let mut v = vec![];
        if let Ok(rd) = std::fs::read_dir(&self.conflict_dir) {
            for e in rd.flatten() {
                let cal = rosie_calendar::event::Calendar::parse(
                    &std::fs::read_to_string(e.path()).unwrap(),
                )
                .unwrap();
                v.extend(cal.events().cloned());
            }
        }
        v
    }
}

/// Edit helper: a local event (new UID).
pub fn local_event(summary: &str, uid: &str) -> rosie_calendar::event::Event {
    let cal =
        rosie_calendar::event::Calendar::parse(&ics(uid, summary, "20261215T100000Z")).unwrap();
    let ev = cal.events().next().unwrap().clone();
    ev
}
