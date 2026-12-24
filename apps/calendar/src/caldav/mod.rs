//! CalDAV client and two-way sync service for the calendar app.
//!
//! The UI owns one [`CalDav`]. It never blocks on the network: reads
//! ([`CalDav::calendars`], [`CalDav::events`]) come from memory, local edits update the
//! cache and the persisted outbox at once and return, and everything that talks to a
//! server (sync, add account, test) runs on a worker thread and reports through
//! [`CalDav::poll`].
//!
//! Modules: [`http`] (transport, errors), [`session`] (credentials + verbs),
//! [`xml`] (bodies and multistatus parser), [`discovery`] (RFC 6764/4791),
//! [`accounts`] + [`secret`] (persisted config and password), [`cache`] (per-calendar
//! cache and outbox), [`sync`] (push/pull), [`util`] (time, hashing, hrefs).
//!
//! Push rules: updates and deletes are always conditional (an unknown etag is fetched
//! with a Depth 0 PROPFIND first; a missing resource takes the conflict path), a PUT
//! reply without ETag triggers that fetch at once, 401/407 stop the push with `Auth`
//! and keep the outbox, and 403 (read-only calendar) saves the edit as a conflict note.
//! [`CalDav::set_tz`] makes saved events carry VTIMEZONEs, DTSTAMP and LAST-MODIFIED;
//! [`CalDav::register_timezones`] teaches a `Tz` the zones defined by synced resources.
//! A real-server check lives in `tests/caldav_radicale.rs` (set `RADICALE_URL`).
//!
//! Locking: `accounts` -> `caches` map -> one calendar's cache; locks are held for
//! in-memory work and small file writes only, never across a network call, so edits
//! made during a sync are merged (the sync checks a per-entry revision counter).

pub mod accounts;
pub mod cache;
pub mod discovery;
pub mod http;
pub mod secret;
pub mod session;
pub mod sync;
pub mod util;
pub mod xml;

use crate::error::{Error, Result};
use crate::event::{generate_uid, Calendar, Event, Item};
use crate::store::uid_to_filename;
use accounts::{Account, AccountStore, CalendarCfg};
use cache::Cache;
use discovery::DiscoverOptions;
use http::{HttpConfig, NetError, Secret, Transport, UreqTransport};
use session::Session;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use sync::{sync_calendar, SyncConfig, SyncReport, Target};

/// Builds a transport; the argument is the account's `allow_http` flag.
pub type TransportFactory = Arc<dyn Fn(bool) -> Arc<dyn Transport> + Send + Sync>;

/// The real HTTP stack (ureq + rustls).
pub fn default_transport_factory() -> TransportFactory {
    Arc::new(|allow_http| {
        Arc::new(UreqTransport::new(HttpConfig::new(allow_http))) as Arc<dyn Transport>
    })
}

/// Tunables; `Default` is what the app uses.
#[derive(Clone)]
pub struct Options {
    pub months_back: u32,
    pub months_forward: u32,
    /// Clock (unix seconds); replaced in tests.
    pub now: fn() -> i64,
    pub discover: DiscoverOptions,
    /// Auto-sync period while the app is open.
    pub auto_interval_secs: i64,
    /// Delay between a local edit and the sync that pushes it.
    pub edit_delay_secs: i64,
    /// Calendars are re-listed from the server at most this often during a sync.
    pub relist_secs: i64,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            months_back: 1,
            months_forward: 12,
            now: util::now_unix,
            discover: DiscoverOptions::default(),
            auto_interval_secs: 15 * 60,
            edit_delay_secs: 4,
            relist_secs: 3600,
        }
    }
}

/// What [`CalDav::poll`] reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceEvent {
    /// Status line for the UI ("Syncing Work...").
    Progress(String),
    /// A sync pass finished (summed over calendars; `error` is the first failure).
    SyncDone(SyncReport),
    /// A new account was saved; value is its id. Start a sync for it next.
    AccountAdded(String),
    /// `start_test` succeeded; the names of the calendars found.
    TestOk(Vec<String>),
    /// Adding or testing an account failed.
    AccountError(NetError),
    /// The events of some calendar changed; re-read `events()` when the generation moved.
    Changed,
}

/// One calendar as the UI lists it. `id` is stable (`<account>/<hash>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarInfo {
    pub id: String,
    pub account: String,
    pub account_label: String,
    pub name: String,
    pub color: Option<String>,
    pub writable: bool,
    pub visible: bool,
    pub last_sync: i64,
    pub last_error: Option<String>,
    pub event_count: usize,
    /// Local changes waiting to be sent.
    pub pending: usize,
}

/// Cheap snapshot of a calendar's events.
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// Changes whenever the calendar content changes.
    pub generation: u64,
    pub events: Arc<Vec<Event>>,
}

#[derive(Default)]
struct Timing {
    last_sync_start: Option<i64>,
    edit_pending_since: Option<i64>,
}

struct Inner {
    conflict_dir: PathBuf,
    factory: TransportFactory,
    opts: Mutex<Options>,
    accounts: Mutex<AccountStore>,
    caches: Mutex<BTreeMap<String, Arc<Mutex<Cache>>>>,
    events: Mutex<VecDeque<ServiceEvent>>,
    syncing: AtomicBool,
    timing: Mutex<Timing>,
    tz: Mutex<Option<Arc<crate::tz::Tz>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Clears the "sync running" flag even if the worker panics.
struct BusyGuard(Arc<Inner>);
impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.syncing.store(false, Ordering::SeqCst);
    }
}

/// The CalDAV service. Cheap to clone (shared state).
#[derive(Clone)]
pub struct CalDav {
    inner: Arc<Inner>,
}

impl CalDav {
    /// Open the service on `base_dir` (`$ROSIE_APP_DATA/caldav`). Conflict notes are
    /// written into `conflict_dir` (the Local calendar folder).
    pub fn open(base_dir: &Path, conflict_dir: &Path, factory: TransportFactory) -> Result<CalDav> {
        CalDav::open_with(base_dir, conflict_dir, factory, Options::default())
    }

    pub fn open_with(
        base_dir: &Path,
        conflict_dir: &Path,
        factory: TransportFactory,
        opts: Options,
    ) -> Result<CalDav> {
        let accounts = AccountStore::load(base_dir)?;
        Ok(CalDav {
            inner: Arc::new(Inner {
                conflict_dir: conflict_dir.to_path_buf(),
                factory,
                opts: Mutex::new(opts),
                accounts: Mutex::new(accounts),
                caches: Mutex::new(BTreeMap::new()),
                events: Mutex::new(VecDeque::new()),
                syncing: AtomicBool::new(false),
                timing: Mutex::new(Timing::default()),
                tz: Mutex::new(None),
            }),
        })
    }

    fn now(&self) -> i64 {
        (lock(&self.inner.opts).now)()
    }

    // ------------------------------------------------------------ reads

    /// All accounts (without passwords).
    pub fn accounts(&self) -> Vec<Account> {
        lock(&self.inner.accounts).accounts.clone()
    }

    /// All calendars of all accounts. Loads each calendar's cache on first use.
    pub fn calendars(&self) -> Vec<CalendarInfo> {
        let accs = self.accounts();
        let mut out = vec![];
        for a in &accs {
            for c in &a.calendars {
                let id = cal_id(&a.id, c);
                let (event_count, pending) = match self.cache(&id) {
                    Ok((cache, _, _)) => {
                        let c = lock(&cache);
                        (c.live_count(), c.outbox.len())
                    }
                    Err(_) => (0, 0),
                };
                out.push(CalendarInfo {
                    id,
                    account: a.id.clone(),
                    account_label: a.label.clone(),
                    name: c.displayname.clone(),
                    color: c.color.clone(),
                    writable: c.writable,
                    visible: c.visible,
                    last_sync: c.last_sync,
                    last_error: c.last_error.clone(),
                    event_count,
                    pending,
                });
            }
        }
        out
    }

    /// Events of a calendar (`None` for an unknown id). Rebuilt only when it changed.
    pub fn events(&self, calendar_id: &str) -> Option<Snapshot> {
        let (cache, _, _) = self.cache(calendar_id).ok()?;
        let (generation, events) = lock(&cache).events_snapshot();
        Some(Snapshot { generation, events })
    }

    fn cache(&self, id: &str) -> Result<(Arc<Mutex<Cache>>, String, CalendarCfg)> {
        get_cache(&self.inner, id)
    }

    // ------------------------------------------------------------ time zones

    /// Give the service the device time-zone data. With it, `create_event` and
    /// `update_event` add a VTIMEZONE for every TZID the event uses (RFC 5545; sabre and
    /// Nextcloud validate this) and stamp DTSTAMP (and LAST-MODIFIED on update) with
    /// the current UTC time. Without it events are saved as given.
    pub fn set_tz(&self, tz: Arc<crate::tz::Tz>) {
        *lock(&self.inner.tz) = Some(tz);
    }

    /// Register the VTIMEZONE components of all cached resources with `tz`, so events
    /// from servers with non-IANA TZIDs (Outlook) resolve. Loads every cache.
    pub fn register_timezones(&self, tz: &crate::tz::Tz) {
        for info in self.calendars() {
            if let Ok((cache, _, _)) = self.cache(&info.id) {
                let c = lock(&cache);
                for (_, e) in c.iter() {
                    if let Some(cal) = &e.cal {
                        cal.register_timezones(tz);
                    }
                }
            }
        }
    }

    /// Stamp an event being saved; `modified` also refreshes LAST-MODIFIED.
    fn stamp(&self, ev: &mut Event, modified: bool) {
        if lock(&self.inner.tz).is_none() {
            return;
        }
        let t = util::fmt_utc(self.now());
        ev.dtstamp = crate::civil::Ndt::parse_ical(&t).ok().map(|x| x.0);
        if modified {
            ev.extra.retain(|p| p.name != "LAST-MODIFIED");
            ev.extra.push(crate::ical::Prop::new("LAST-MODIFIED", t));
        }
    }

    fn ensure_tz(&self, cal: &mut Calendar) {
        let tz = lock(&self.inner.tz).clone();
        if let Some(tz) = tz {
            cal.ensure_timezones(&tz);
        }
    }

    // ------------------------------------------------------------ local edits

    fn writable_cache(&self, id: &str) -> Result<(Arc<Mutex<Cache>>, CalendarCfg)> {
        let (cache, _, cfg) = self.cache(id)?;
        if !cfg.writable {
            return Err(Error::Invalid("this calendar is read-only".into()));
        }
        Ok((cache, cfg))
    }

    fn edited(&self) {
        let now = self.now();
        lock(&self.inner.timing).edit_pending_since = Some(now);
    }

    /// Add an event (a UID is generated when empty). Returns the UID.
    pub fn create_event(&self, calendar_id: &str, ev: &Event) -> Result<String> {
        let (cache, cfg) = self.writable_cache(calendar_id)?;
        let mut ev = ev.clone();
        if ev.uid.is_empty() {
            ev.uid = generate_uid();
        }
        let href = format!("{}{}", dir_href(&cfg.href), uid_to_filename(&ev.uid)?);
        self.stamp(&mut ev, false);
        let mut cal = Calendar::new();
        cal.items.push(Item::Event(Box::new(ev.clone())));
        self.ensure_tz(&mut cal);
        {
            let mut c = lock(&cache);
            if c.href_for_uid(&ev.uid).is_some() || c.get(&href).is_some() {
                return Err(Error::Exists(ev.uid));
            }
            c.local_create(&href, cal);
            c.save_all()?;
        }
        self.edited();
        Ok(ev.uid)
    }

    /// Replace the event with the same UID (and `recurrence_id`); other parts of the
    /// resource (time zones, overrides) are kept.
    pub fn update_event(&self, calendar_id: &str, ev: &Event) -> Result<()> {
        let (cache, _) = self.writable_cache(calendar_id)?;
        let mut ev = ev.clone();
        self.stamp(&mut ev, true);
        let ev = &ev;
        {
            let mut c = lock(&cache);
            let href = c
                .href_for_uid(&ev.uid)
                .ok_or_else(|| Error::NotFound(ev.uid.clone()))?;
            let mut cal = c
                .get(&href)
                .and_then(|e| e.cal.clone())
                .ok_or_else(|| Error::Invalid("event cannot be edited".into()))?;
            let mut replaced = false;
            for it in cal.items.iter_mut() {
                if let Item::Event(e) = it {
                    if e.uid == ev.uid && e.recurrence_id == ev.recurrence_id {
                        **e = ev.clone();
                        replaced = true;
                    }
                }
            }
            if !replaced {
                cal.items.push(Item::Event(Box::new(ev.clone())));
            }
            self.ensure_tz(&mut cal);
            c.local_update(&href, cal);
            c.save_all()?;
        }
        self.edited();
        Ok(())
    }

    /// Delete the whole resource of `uid` (repeating series with its overrides).
    pub fn delete_event(&self, calendar_id: &str, uid: &str) -> Result<()> {
        let (cache, _) = self.writable_cache(calendar_id)?;
        {
            let mut c = lock(&cache);
            let href = c
                .href_for_uid(uid)
                .ok_or_else(|| Error::NotFound(uid.to_string()))?;
            c.local_delete(&href);
            c.save_all()?;
        }
        self.edited();
        Ok(())
    }

    /// Move an event to another calendar: create there, delete here.
    pub fn move_event(&self, from: &str, to: &str, uid: &str) -> Result<()> {
        if from == to {
            return Ok(());
        }
        let (src, _) = self.writable_cache(from)?;
        let (dst, dcfg) = self.writable_cache(to)?;
        let (cal, shref) = {
            let c = lock(&src);
            let href = c
                .href_for_uid(uid)
                .ok_or_else(|| Error::NotFound(uid.to_string()))?;
            let cal = c
                .get(&href)
                .and_then(|e| e.cal.clone())
                .ok_or_else(|| Error::Invalid("event cannot be moved".into()))?;
            (cal, href)
        };
        let href = format!("{}{}", dir_href(&dcfg.href), uid_to_filename(uid)?);
        {
            let mut d = lock(&dst);
            if d.href_for_uid(uid).is_some() || d.get(&href).is_some() {
                return Err(Error::Exists(uid.to_string()));
            }
            d.local_create(&href, cal);
            d.save_all()?;
        }
        {
            let mut s = lock(&src);
            s.local_delete(&shref);
            s.save_all()?;
        }
        self.edited();
        Ok(())
    }

    // ------------------------------------------------------------ settings

    pub fn set_visible(&self, calendar_id: &str, visible: bool) -> Result<()> {
        let (aid, hash) = split_id(calendar_id)?;
        {
            let mut a = lock(&self.inner.accounts);
            let acc = a
                .get_mut(aid)
                .ok_or_else(|| Error::NotFound(calendar_id.to_string()))?;
            let cfg = acc
                .calendars
                .iter_mut()
                .find(|c| c.hash() == hash)
                .ok_or_else(|| Error::NotFound(calendar_id.to_string()))?;
            cfg.visible = visible;
            a.save()?;
        }
        if visible {
            self.edited();
        }
        Ok(())
    }

    /// Remove an account with its password and caches. Refused while a sync runs.
    pub fn remove_account(&self, account_id: &str) -> Result<()> {
        if self.inner.syncing.load(Ordering::SeqCst) {
            return Err(Error::Invalid(
                "a sync is running; try again in a moment".into(),
            ));
        }
        lock(&self.inner.caches).retain(|k, _| !k.starts_with(&format!("{account_id}/")));
        lock(&self.inner.accounts).remove(account_id)
    }

    /// Months of history and future to sync (default 1 and 12). A window that moved by
    /// more than 7 days triggers a full windowed resync at the next sync.
    pub fn set_window(&self, months_back: u32, months_forward: u32) {
        let mut o = lock(&self.inner.opts);
        o.months_back = months_back;
        o.months_forward = months_forward;
    }

    // ------------------------------------------------------------ background work

    /// Pending events for the UI.
    pub fn poll(&self) -> Vec<ServiceEvent> {
        lock(&self.inner.events).drain(..).collect()
    }

    pub fn is_syncing(&self) -> bool {
        self.inner.syncing.load(Ordering::SeqCst)
    }

    /// Should the UI call [`start_sync`](Self::start_sync) now? True right after the app
    /// opened (first call), a few seconds after a local edit and every 15 minutes.
    pub fn should_auto_sync(&self, now_unix: i64) -> bool {
        if self.is_syncing() {
            return false;
        }
        let has_visible = lock(&self.inner.accounts)
            .accounts
            .iter()
            .any(|a| a.calendars.iter().any(|c| c.visible));
        if !has_visible {
            return false;
        }
        let o = lock(&self.inner.opts).clone();
        let t = lock(&self.inner.timing);
        match (t.last_sync_start, t.edit_pending_since) {
            (None, _) => true,
            (_, Some(e)) if now_unix - e >= o.edit_delay_secs => true,
            (Some(l), _) => now_unix - l >= o.auto_interval_secs,
        }
    }

    /// Start a sync of one account or of all, unless one is already running. Returns
    /// whether a worker was started.
    pub fn start_sync(&self, account: Option<&str>) -> bool {
        if self.inner.syncing.swap(true, Ordering::SeqCst) {
            return false;
        }
        let now = self.now();
        {
            let mut t = lock(&self.inner.timing);
            t.last_sync_start = Some(now);
            t.edit_pending_since = None;
        }
        let inner = self.inner.clone();
        let only = account.map(str::to_string);
        std::thread::spawn(move || {
            let _guard = BusyGuard(inner.clone());
            let report = run_sync(&inner, only.as_deref());
            push_event(&inner, ServiceEvent::SyncDone(report));
        });
        true
    }

    /// Discover and save a new account in the background; result via
    /// [`ServiceEvent::AccountAdded`] or [`ServiceEvent::AccountError`].
    pub fn start_add_account(&self, input: &str, username: &str, password: &str, allow_http: bool) {
        self.spawn_discovery(input, username, password, allow_http, true);
    }

    /// Like `start_add_account` but saves nothing; result via [`ServiceEvent::TestOk`].
    pub fn start_test(&self, input: &str, username: &str, password: &str, allow_http: bool) {
        self.spawn_discovery(input, username, password, allow_http, false);
    }

    fn spawn_discovery(
        &self,
        input: &str,
        username: &str,
        password: &str,
        allow_http: bool,
        save: bool,
    ) {
        let inner = self.inner.clone();
        let (input, username, pass) = (
            input.to_string(),
            username.to_string(),
            Secret::new(password),
        );
        std::thread::spawn(move || {
            push_event(
                &inner,
                ServiceEvent::Progress("Contacting the server...".into()),
            );
            let ev = match discover_account(&inner, &input, &username, pass, allow_http, save) {
                Ok(e) => e,
                Err(e) => ServiceEvent::AccountError(e),
            };
            push_event(&inner, ev);
        });
    }
}

fn push_event(inner: &Inner, e: ServiceEvent) {
    lock(&inner.events).push_back(e);
}

fn split_id(id: &str) -> Result<(&str, &str)> {
    id.split_once('/')
        .ok_or_else(|| Error::NotFound(id.to_string()))
}

fn cal_id(account: &str, c: &CalendarCfg) -> String {
    format!("{account}/{}", c.hash())
}

fn dir_href(h: &str) -> String {
    if h.ends_with('/') {
        h.to_string()
    } else {
        format!("{h}/")
    }
}

fn get_cache(inner: &Inner, id: &str) -> Result<(Arc<Mutex<Cache>>, String, CalendarCfg)> {
    let (aid, hash) = split_id(id)?;
    let (cfg, dir) = {
        let a = lock(&inner.accounts);
        let acc = a.get(aid).ok_or_else(|| Error::NotFound(id.to_string()))?;
        let cfg = acc
            .calendars
            .iter()
            .find(|c| c.hash() == hash)
            .ok_or_else(|| Error::NotFound(id.to_string()))?
            .clone();
        let dir = a.calendar_dir(aid, &cfg);
        (cfg, dir)
    };
    let mut caches = lock(&inner.caches);
    if let Some(c) = caches.get(id) {
        return Ok((c.clone(), aid.to_string(), cfg));
    }
    let c = Arc::new(Mutex::new(Cache::load(&dir)?));
    caches.insert(id.to_string(), c.clone());
    Ok((c, aid.to_string(), cfg))
}

fn session_for(inner: &Inner, acc: &Account) -> std::result::Result<Session, NetError> {
    let pass = lock(&inner.accounts)
        .password(&acc.id)
        .map_err(|_| NetError::Auth)?;
    Ok(Session::new(
        (inner.factory)(acc.allow_http),
        &acc.username,
        pass,
        acc.allow_http,
    ))
}

fn discover_account(
    inner: &Inner,
    input: &str,
    username: &str,
    pass: Secret,
    allow_http: bool,
    save: bool,
) -> std::result::Result<ServiceEvent, NetError> {
    let (clean, url_user) = discovery::sanitize_input(input);
    let user = if !username.trim().is_empty() {
        username.trim().to_string()
    } else if let Some(u) = url_user {
        u
    } else if clean.contains('@') && !clean.contains("://") {
        clean.clone()
    } else {
        return Err(NetError::BadInput("Enter your user name.".into()));
    };
    let opts = lock(&inner.opts).discover.clone();
    let session = Session::new((inner.factory)(allow_http), &user, pass.clone(), allow_http);
    if !save {
        let cals = discovery::test_connection(&session, input, &opts)?;
        return Ok(ServiceEvent::TestOk(
            cals.into_iter().map(|c| c.displayname).collect(),
        ));
    }
    let (acc, _cals) = discovery::discover(&session, input, &opts)?;
    let mut a = lock(&inner.accounts);
    if a.accounts
        .iter()
        .any(|x| x.home_url == acc.home_url && x.username == acc.username)
    {
        return Err(NetError::Protocol("this account is already added".into()));
    }
    let id = acc.id.clone();
    a.add(acc, &pass)
        .map_err(|_| NetError::Protocol("cannot save the account".into()))?;
    Ok(ServiceEvent::AccountAdded(id))
}

fn run_sync(inner: &Arc<Inner>, only: Option<&str>) -> SyncReport {
    let opts = lock(&inner.opts).clone();
    let now = (opts.now)();
    let cfg = SyncConfig {
        conflict_dir: inner.conflict_dir.clone(),
        months_back: opts.months_back,
        months_forward: opts.months_forward,
        now,
    };
    let mut total = SyncReport::default();
    let accs: Vec<Account> = lock(&inner.accounts)
        .accounts
        .iter()
        .filter(|a| only.map(|o| o == a.id).unwrap_or(true))
        .cloned()
        .collect();
    for acc in accs {
        let session = match session_for(inner, &acc) {
            Ok(s) => s,
            Err(e) => {
                total.error.get_or_insert(e);
                continue;
            }
        };
        let mut acc = acc;
        if !acc.principal_url.is_empty() && now - acc.last_list >= opts.relist_secs {
            match discovery::list_calendars(&session, &acc.home_url) {
                Ok(found) if !found.is_empty() => {
                    let mut a = lock(&inner.accounts);
                    if let Some(live) = a.get_mut(&acc.id) {
                        accounts::merge_calendars(live, &found);
                        acc = live.clone();
                    }
                    let _ = a.save();
                }
                Err(NetError::Auth) => {
                    total.error.get_or_insert(NetError::Auth);
                    continue;
                }
                _ => {}
            }
        }
        for cal in acc.calendars.iter().filter(|c| c.visible) {
            push_event(
                inner,
                ServiceEvent::Progress(format!("Syncing {}...", cal.displayname)),
            );
            let id = cal_id(&acc.id, cal);
            let cache = match get_cache(inner, &id) {
                Ok((c, _, _)) => c,
                Err(_) => continue,
            };
            let target = Target {
                url: cal.url.clone(),
                name: cal.displayname.clone(),
            };
            let rep = sync_calendar(&session, &cache, &target, &cfg);
            {
                let (ctag, token) = {
                    let c = lock(&cache);
                    (c.meta.ctag.clone(), c.meta.sync_token.clone())
                };
                let mut a = lock(&inner.accounts);
                if let Some(live) = a
                    .get_mut(&acc.id)
                    .and_then(|x| x.calendars.iter_mut().find(|c| c.href == cal.href))
                {
                    live.ctag = ctag;
                    live.sync_token = token;
                    match &rep.error {
                        None => {
                            live.last_sync = now;
                            live.last_error = None;
                        }
                        Some(e) => live.last_error = Some(e.message_at(now)),
                    }
                }
                let _ = a.save();
            }
            if rep.touched() {
                push_event(inner, ServiceEvent::Changed);
            }
            let auth = rep.error == Some(NetError::Auth);
            total.merge(rep);
            if auth {
                break;
            }
        }
    }
    total
}
