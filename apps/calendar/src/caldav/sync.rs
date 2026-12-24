//! Two-way sync of one calendar collection over a [`Session`].
//!
//! Order: push first (replay the outbox), then pull.
//!
//! Push: `Create` = PUT with `If-None-Match: *`, `Update` = PUT with `If-Match`,
//! `Delete` = DELETE with `If-Match`. The new ETag comes from the response; when the
//! server sends none the entry's etag becomes unknown and the pull fetches it.
//! Conflicts (412, or 404 on update) are resolved server-wins without losing data:
//! the server copy goes into the cache and the local version is written as a
//! *conflict note*, a new event file with a fresh UID and the summary prefixed
//! `Conflict copy: `, into `SyncConfig::conflict_dir`. An identical server copy
//! (ignoring DTSTAMP, LAST-MODIFIED, SEQUENCE, PRODID, CREATED) is not a conflict.
//! Transport errors stop the push and keep the rest of the outbox.
//!
//! Pull: with a stored sync-token, one `sync-collection` REPORT returns the changes
//! (changed hrefs are fetched with `calendar-multiget` in batches that halve on
//! 413/507/timeouts). Without one, the collection tag (`getctag`) decides whether
//! anything changed; if so a windowed `calendar-query` lists etags and only
//! differences are fetched. The first sync, a stale/invalid token or a window that
//! moved by more than 7 days does a full windowed resync (the sync-token is read
//! *before* the query so no change is missed). Locally dirty entries are never
//! overwritten by the pull; their conflict surfaces on push. Requests are sequential.
//!
//! The cache lock is held only for short in-memory updates and the file write, never
//! across a network call, so the UI can keep editing during a sync.

use super::cache::{Cache, Change, Op};
use super::http::{status_error, NetError, Resp};
use super::session::Session;
use super::util::{canon_href, href_key, resolve};
use super::xml;
use crate::event::{generate_uid, Calendar, Item};
use crate::store::{uid_to_filename, write_atomic};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

const DAY: i64 = 86_400;
/// How far the window may drift before everything is re-listed.
const WINDOW_SLACK: i64 = 7 * DAY;
const FIRST_BATCH: usize = 50;

#[derive(Clone, Debug)]
pub struct SyncConfig {
    /// Where conflict notes (new event files) are written: the Local calendar folder.
    pub conflict_dir: PathBuf,
    pub months_back: u32,
    pub months_forward: u32,
    pub now: i64,
}

impl SyncConfig {
    pub fn window(&self) -> (i64, i64) {
        (
            self.now - self.months_back as i64 * 30 * DAY,
            self.now + self.months_forward as i64 * 30 * DAY,
        )
    }
}

/// The collection being synced.
#[derive(Clone, Debug)]
pub struct Target {
    /// Absolute URL of the collection.
    pub url: String,
    /// Display name (used in conflict notes).
    pub name: String,
}

/// Outcome of one sync.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub added: u32,
    pub changed: u32,
    pub removed: u32,
    pub pushed: u32,
    pub conflicts: u32,
    /// Human-readable lines about conflicts and rejected changes.
    pub notes: Vec<String>,
    pub error: Option<NetError>,
}

impl SyncReport {
    pub fn merge(&mut self, o: SyncReport) {
        self.added += o.added;
        self.changed += o.changed;
        self.removed += o.removed;
        self.pushed += o.pushed;
        self.conflicts += o.conflicts;
        self.notes.extend(o.notes);
        if self.error.is_none() {
            self.error = o.error;
        }
    }
    /// Anything that changed the cache.
    pub fn touched(&self) -> bool {
        self.added + self.changed + self.removed + self.pushed + self.conflicts > 0
    }
}

fn lk(c: &Mutex<Cache>) -> MutexGuard<'_, Cache> {
    c.lock().unwrap_or_else(|e| e.into_inner())
}

fn disk(_: crate::error::Error) -> NetError {
    NetError::Protocol("cannot write the local cache".into())
}

/// Sync one calendar. Never panics on server data; failures land in `report.error`.
pub fn sync_calendar(
    s: &Session,
    cache: &Mutex<Cache>,
    t: &Target,
    cfg: &SyncConfig,
) -> SyncReport {
    let mut rep = SyncReport::default();
    let r = push(s, cache, t, cfg, &mut rep).and_then(|_| pull(s, cache, t, cfg, &mut rep));
    if let Err(e) = r {
        rep.error = Some(e);
    }
    rep
}

// ---------------------------------------------------------------- push

struct Job {
    op: Op,
    text: String,
    rev: u64,
    etag: Option<String>,
}

fn next_job(cache: &Mutex<Cache>) -> Option<Job> {
    let mut c = lk(cache);
    loop {
        let op = c.outbox.ops.first()?.clone();
        match c.get(op.href()) {
            Some(e) => {
                return Some(Job {
                    text: e.text(),
                    rev: e.rev,
                    etag: e.etag.clone(),
                    op,
                })
            }
            None => {
                // Stale operation without an entry.
                c.outbox.remove(op.href());
            }
        }
    }
}

fn put_url(t: &Target, href: &str) -> String {
    resolve(&t.url, href)
        .map(|u| u.to_string())
        .unwrap_or_else(|| href.to_string())
}

fn push(
    s: &Session,
    cache: &Mutex<Cache>,
    t: &Target,
    cfg: &SyncConfig,
    rep: &mut SyncReport,
) -> Result<(), NetError> {
    while let Some(mut job) = next_job(cache) {
        let href = job.op.href().to_string();
        let url = put_url(t, &href);
        if job.etag.is_none() && !matches!(job.op, Op::Create { .. }) {
            // Never send an update or delete unconditionally: learn the etag first.
            match fetch_etag(s, &url)? {
                Some(e) => job.etag = Some(e),
                None if matches!(job.op, Op::Delete { .. }) => {
                    let mut c = lk(cache);
                    c.mark_deleted(&href, job.rev);
                    c.save_all().map_err(disk)?;
                    rep.pushed += 1;
                    continue;
                }
                None => {
                    resolve_conflict(s, cache, t, cfg, &job, "it was deleted on the server", rep)?;
                    continue;
                }
            }
        }
        match &job.op {
            Op::Create { .. } | Op::Update { .. } => {
                let (hk, hv) = match &job.op {
                    Op::Create { .. } => ("If-None-Match", Some("*".to_string())),
                    _ => ("If-Match", job.etag.clone()),
                };
                let mut headers = vec![("Content-Type", "text/calendar; charset=utf-8")];
                if let Some(v) = &hv {
                    headers.push((hk, v.as_str()));
                }
                let resp = s.send("PUT", &url, &headers, job.text.clone().into_bytes())?;
                match resp.status {
                    200..=299 => {
                        // No ETag in the reply (or a weak one we cannot trust): ask for it now.
                        let etag = match resp.etag() {
                            Some(e) => Some(e),
                            None => fetch_etag(s, &url).unwrap_or(None),
                        };
                        let mut c = lk(cache);
                        c.mark_pushed(&href, job.rev, etag);
                        c.save_all().map_err(disk)?;
                        rep.pushed += 1;
                    }
                    401 | 407 => return Err(NetError::Auth),
                    403 => resolve_conflict(
                        s,
                        cache,
                        t,
                        cfg,
                        &job,
                        "the calendar is read-only on the server",
                        rep,
                    )?,
                    412 => {
                        let why = if matches!(job.op, Op::Create { .. }) {
                            "an event with this name already exists on the server"
                        } else {
                            "it was changed on the server at the same time"
                        };
                        resolve_conflict(s, cache, t, cfg, &job, why, rep)?;
                    }
                    404 | 410 if matches!(job.op, Op::Update { .. }) => {
                        resolve_conflict(
                            s,
                            cache,
                            t,
                            cfg,
                            &job,
                            "it was deleted on the server",
                            rep,
                        )?;
                    }
                    404 if matches!(job.op, Op::Create { .. }) => return Err(NetError::NotFound),
                    st @ (408 | 429 | 500..=599) => return Err(status_error(st)),
                    st => {
                        let why = format!("the server rejected it (HTTP {st})");
                        resolve_conflict(s, cache, t, cfg, &job, &why, rep)?;
                    }
                }
            }
            Op::Delete { .. } => {
                let mut headers = vec![];
                if let Some(e) = &job.etag {
                    headers.push(("If-Match", e.as_str()));
                }
                let resp = s.send("DELETE", &url, &headers, vec![])?;
                match resp.status {
                    200..=299 | 404 | 410 => {
                        let mut c = lk(cache);
                        c.mark_deleted(&href, job.rev);
                        c.save_all().map_err(disk)?;
                        rep.pushed += 1;
                    }
                    401 | 407 => return Err(NetError::Auth),
                    403 => resolve_conflict(
                        s,
                        cache,
                        t,
                        cfg,
                        &job,
                        "the calendar is read-only on the server",
                        rep,
                    )?,
                    412 => resolve_conflict(
                        s,
                        cache,
                        t,
                        cfg,
                        &job,
                        "it was changed on the server, so it was not deleted",
                        rep,
                    )?,
                    st @ (408 | 429 | 500..=599) => return Err(status_error(st)),
                    st => {
                        let why = format!("the server refused the delete (HTTP {st})");
                        resolve_conflict(s, cache, t, cfg, &job, &why, rep)?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Current etag of one resource (`None` when it does not exist).
fn fetch_etag(s: &Session, url: &str) -> Result<Option<String>, NetError> {
    let resp = s.propfind(url, 0, &xml::propfind_etag())?;
    match resp.status {
        207 => {
            let ms = xml::parse_multistatus(&resp.text())?;
            ms.responses
                .into_iter()
                .find_map(|r| r.props.etag)
                .map(Some)
                .ok_or_else(|| NetError::Protocol("no etag in reply".into()))
        }
        404 | 410 => Ok(None),
        st => Err(status_error(st)),
    }
}

/// Text of an iCalendar document with volatile properties removed, for equality.
pub fn normalize(text: &str) -> String {
    let cal = match Calendar::parse(text) {
        Ok(c) => c.to_ics(),
        Err(_) => text.to_string(),
    };
    let mut out = String::new();
    let mut skipping = false;
    for line in cal.replace("\r\n", "\n").lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            if !skipping {
                out.push_str(line);
                out.push('\n');
            }
            continue;
        }
        let up = line.to_ascii_uppercase();
        skipping = ["DTSTAMP", "LAST-MODIFIED", "SEQUENCE", "PRODID", "CREATED"]
            .iter()
            .any(|p| {
                up.starts_with(p) && matches!(up.as_bytes().get(p.len()), Some(b':') | Some(b';'))
            });
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Write the local version as a new event file in the conflict directory.
fn write_note(cfg: &SyncConfig, calendar: &str, text: &str, why: &str) -> Result<(), NetError> {
    let mut cal = Calendar::parse(text)
        .map_err(|_| NetError::Protocol("cannot keep the conflicting event".into()))?;
    let uid = generate_uid();
    let line = format!("Conflict in calendar \"{calendar}\": {why}.");
    for it in cal.items.iter_mut() {
        if let Item::Event(e) = it {
            e.uid = uid.clone();
            e.summary = format!("Conflict copy: {}", e.summary);
            e.description = if e.description.is_empty() {
                line.clone()
            } else {
                format!("{}\n{line}", e.description)
            };
        }
    }
    cal.props.retain(|p| p.name != "METHOD");
    std::fs::create_dir_all(&cfg.conflict_dir).map_err(|e| disk(e.into()))?;
    let name = uid_to_filename(&uid).map_err(disk)?;
    write_atomic(&cfg.conflict_dir.join(name), cal.to_ics().as_bytes()).map_err(disk)
}

fn resolve_conflict(
    s: &Session,
    cache: &Mutex<Cache>,
    t: &Target,
    cfg: &SyncConfig,
    job: &Job,
    why: &str,
    rep: &mut SyncReport,
) -> Result<(), NetError> {
    let href = job.op.href().to_string();
    let mut server: Option<(Option<String>, String)> = None;
    let mut batch = 1;
    fetch_many(
        s,
        t,
        std::slice::from_ref(&href),
        &mut batch,
        &mut |items| {
            for it in items {
                if let Fetched::Data { etag, text, .. } = it {
                    server = Some((etag, text));
                }
            }
        },
    )?;
    let is_delete = matches!(job.op, Op::Delete { .. });
    let why = if server.is_none() && matches!(job.op, Op::Update { .. }) {
        "it was deleted on the server"
    } else {
        why
    };
    // A retried create that already arrived is not a conflict.
    if !is_delete {
        if let Some((etag, text)) = &server {
            if normalize(text) == normalize(&job.text) {
                let mut c = lk(cache);
                c.remote_put(&href, etag.clone(), text, true);
                c.save_all().map_err(disk)?;
                rep.pushed += 1;
                return Ok(());
            }
        }
        write_note(cfg, &t.name, &job.text, why)?;
    }
    let mut c = lk(cache);
    match server {
        Some((etag, text)) => {
            c.remote_put(&href, etag, &text, true);
        }
        None => {
            c.remote_remove(&href, true);
        }
    }
    c.save_all().map_err(disk)?;
    drop(c);
    rep.conflicts += 1;
    rep.notes.push(if is_delete {
        format!("A delete in \"{}\" was undone: {why}.", t.name)
    } else {
        format!("Conflict in \"{}\": {why}. The server version was kept; your version is saved as a copy.", t.name)
    });
    Ok(())
}

// ---------------------------------------------------------------- fetching

enum Fetched {
    Data {
        href: String,
        etag: Option<String>,
        text: String,
    },
    Gone(String),
}

/// `calendar-multiget` for `hrefs` in batches. A batch is halved (down to 1) and
/// retried when the server answers 413/507 or times out.
fn fetch_many(
    s: &Session,
    t: &Target,
    hrefs: &[String],
    batch: &mut usize,
    sink: &mut dyn FnMut(Vec<Fetched>),
) -> Result<(), NetError> {
    let mut i = 0;
    while i < hrefs.len() {
        let end = (i + (*batch).max(1)).min(hrefs.len());
        let chunk = &hrefs[i..end];
        let resp: Result<Resp, NetError> = s.report(&t.url, &xml::multiget(chunk));
        let shrink = match &resp {
            Ok(r) => matches!(r.status, 413 | 507),
            Err(NetError::Timeout) => true,
            Err(_) => false,
        };
        if shrink {
            if *batch > 1 {
                *batch = (*batch / 2).max(1);
                continue;
            }
            return Err(match resp {
                Ok(r) => status_error(r.status),
                Err(e) => e,
            });
        }
        let resp = resp?;
        if resp.status != 207 {
            return Err(status_error(resp.status));
        }
        let ms = xml::parse_multistatus(&resp.text())?;
        let mut out = vec![];
        for r in ms.responses {
            let href = canon_href(&t.url, &r.href);
            if matches!(r.status, Some(404) | Some(410)) {
                out.push(Fetched::Gone(href));
            } else if let Some(text) = r.props.calendar_data {
                out.push(Fetched::Data {
                    href,
                    etag: r.props.etag,
                    text,
                });
            }
        }
        sink(out);
        i = end;
    }
    Ok(())
}

/// Fetch and store; counts into the report.
fn fetch_and_store(
    s: &Session,
    cache: &Mutex<Cache>,
    t: &Target,
    hrefs: &[String],
    rep: &mut SyncReport,
) -> Result<(), NetError> {
    let mut batch = FIRST_BATCH;
    let mut store_err = None;
    let r = fetch_many(s, t, hrefs, &mut batch, &mut |items| {
        let mut c = lk(cache);
        for it in items {
            match it {
                Fetched::Data { href, etag, text } => match c.remote_put(&href, etag, &text, false)
                {
                    Change::Added => rep.added += 1,
                    Change::Changed => rep.changed += 1,
                    Change::Same => {}
                },
                Fetched::Gone(href) => {
                    if c.remote_remove(&href, false) {
                        rep.removed += 1;
                    }
                }
            }
        }
        if let Err(e) = c.save() {
            store_err = Some(disk(e));
        }
    });
    r?;
    store_err.map_or(Ok(()), Err)
}

// ---------------------------------------------------------------- pull

fn fetch_state(s: &Session, t: &Target) -> Result<(Option<String>, Option<String>), NetError> {
    let resp = s.propfind(&t.url, 0, &xml::propfind_state())?;
    match resp.status {
        207 => {
            let ms = xml::parse_multistatus(&resp.text())?;
            let p = ms
                .responses
                .into_iter()
                .next()
                .map(|r| r.props)
                .unwrap_or_default();
            Ok((p.ctag, p.sync_token))
        }
        st => Err(status_error(st)),
    }
}

fn query_list(
    s: &Session,
    t: &Target,
    from: i64,
    to: i64,
) -> Result<Vec<(String, Option<String>)>, NetError> {
    let resp = s.report(&t.url, &xml::calendar_query(from, to))?;
    if resp.status != 207 {
        return Err(status_error(resp.status));
    }
    let ms = xml::parse_multistatus(&resp.text())?;
    let me = href_key(&t.url, &t.url);
    Ok(ms
        .responses
        .into_iter()
        .filter(|r| {
            r.status.map(|s| (200..300).contains(&s)).unwrap_or(true)
                && href_key(&t.url, &r.href) != me
        })
        .map(|r| (canon_href(&t.url, &r.href), r.props.etag))
        .collect())
}

fn finish(
    cache: &Mutex<Cache>,
    cfg: &SyncConfig,
    f: impl FnOnce(&mut Cache),
) -> Result<(), NetError> {
    let mut c = lk(cache);
    f(&mut c);
    c.meta.last_sync = cfg.now;
    c.save().map_err(disk)
}

/// Full windowed resync. `state` is the (ctag, sync-token) read *before* the listing.
fn full_resync(
    s: &Session,
    cache: &Mutex<Cache>,
    t: &Target,
    cfg: &SyncConfig,
    state: (Option<String>, Option<String>),
    rep: &mut SyncReport,
) -> Result<(), NetError> {
    let (from, to) = cfg.window();
    let listed = query_list(s, t, from, to)?;
    let mut fetch = vec![];
    {
        let mut c = lk(cache);
        let listed_set: std::collections::HashSet<&str> =
            listed.iter().map(|(h, _)| h.as_str()).collect();
        let stale: Vec<String> = c
            .iter()
            .filter(|(h, e)| !e.dirty && !e.deleted && !listed_set.contains(h.as_str()))
            .map(|(h, _)| h.clone())
            .collect();
        for h in stale {
            if c.remote_remove(&h, false) {
                rep.removed += 1;
            }
        }
        for (h, etag) in &listed {
            match c.get(h) {
                Some(e) if e.dirty || e.deleted => {}
                Some(e) if etag.is_some() && e.etag == *etag => {}
                _ => fetch.push(h.clone()),
            }
        }
        c.save().map_err(disk)?;
    }
    fetch_and_store(s, cache, t, &fetch, rep)?;
    finish(cache, cfg, |c| {
        let no_sc = c.meta.no_sync_collection;
        c.meta.ctag = state.0;
        c.meta.sync_token = if no_sc { None } else { state.1 };
        c.meta.window = Some((from, to));
        c.meta.last_full_sync = cfg.now;
    })
}

fn pull(
    s: &Session,
    cache: &Mutex<Cache>,
    t: &Target,
    cfg: &SyncConfig,
    rep: &mut SyncReport,
) -> Result<(), NetError> {
    let (token, no_sc, window, ctag) = {
        let c = lk(cache);
        (
            c.meta.sync_token.clone(),
            c.meta.no_sync_collection,
            c.meta.window,
            c.meta.ctag.clone(),
        )
    };
    let (from, to) = cfg.window();
    let stale = window
        .map(|w| (from - w.0).abs() > WINDOW_SLACK || (to - w.1).abs() > WINDOW_SLACK)
        .unwrap_or(true);
    if stale {
        let state = fetch_state(s, t)?;
        return full_resync(s, cache, t, cfg, state, rep);
    }
    if let (Some(tok), false) = (token, no_sc) {
        match incremental(s, cache, t, cfg, tok, rep)? {
            Inc::Done => return Ok(()),
            Inc::Resync => {
                let state = fetch_state(s, t)?;
                return full_resync(s, cache, t, cfg, state, rep);
            }
            Inc::Unsupported => {
                lk(cache).meta.no_sync_collection = true;
            }
        }
    }
    // ctag mode
    let state = fetch_state(s, t)?;
    if state.0.is_some() && state.0 == ctag {
        return finish(cache, cfg, |_| {});
    }
    full_resync(s, cache, t, cfg, state, rep)
}

enum Inc {
    Done,
    Resync,
    Unsupported,
}

fn incremental(
    s: &Session,
    cache: &Mutex<Cache>,
    t: &Target,
    cfg: &SyncConfig,
    mut token: String,
    rep: &mut SyncReport,
) -> Result<Inc, NetError> {
    let me = href_key(&t.url, &t.url);
    for _ in 0..100 {
        let resp = s.report(&t.url, &xml::sync_collection(Some(&token)))?;
        match resp.status {
            207 => {}
            400 => return Ok(Inc::Resync),
            403 | 409 if xml::is_invalid_sync_token(&resp.text()) => return Ok(Inc::Resync),
            403 | 405 | 501 => return Ok(Inc::Unsupported),
            st => return Err(status_error(st)),
        }
        let ms = xml::parse_multistatus(&resp.text())?;
        let mut fetch = vec![];
        let mut truncated = false;
        {
            let mut c = lk(cache);
            for r in &ms.responses {
                if href_key(&t.url, &r.href) == me {
                    truncated |= r.status == Some(507);
                    continue;
                }
                let href = canon_href(&t.url, &r.href);
                match r.status {
                    Some(404) | Some(410) => {
                        if c.remote_remove(&href, false) {
                            rep.removed += 1;
                        }
                    }
                    Some(st) if !(200..300).contains(&st) => {}
                    _ => match c.get(&href) {
                        Some(e) if e.dirty || e.deleted => {}
                        Some(e) if r.props.etag.is_some() && e.etag == r.props.etag => {}
                        _ => fetch.push(href),
                    },
                }
            }
            c.save().map_err(disk)?;
        }
        fetch_and_store(s, cache, t, &fetch, rep)?;
        let new_token = ms.sync_token.unwrap_or_else(|| token.clone());
        token = new_token.clone();
        finish(cache, cfg, |c| c.meta.sync_token = Some(new_token))?;
        if !truncated {
            return Ok(Inc::Done);
        }
    }
    Err(NetError::Protocol("sync did not finish".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_ignores_volatile_props() {
        let a = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//a//EN\r\nBEGIN:VEVENT\r\nUID:u\r\nDTSTAMP:20260101T000000Z\r\nSEQUENCE:1\r\nDTSTART:20261210T090000Z\r\nSUMMARY:X\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let b = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//b//EN\r\nBEGIN:VEVENT\r\nUID:u\r\nDTSTAMP:20260202T000000Z\r\nLAST-MODIFIED:20260202T000000Z\r\nDTSTART:20261210T090000Z\r\nSUMMARY:X\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let c = b.replace("SUMMARY:X", "SUMMARY:Y");
        assert_eq!(normalize(a), normalize(b));
        assert_ne!(normalize(a), normalize(&c));
    }
}
