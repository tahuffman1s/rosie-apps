//! Local cache of one remote calendar plus its outbox of pending changes.
//!
//! One file per calendar (`cache.json`; FAT is slow with thousands of small files)
//! maps resource href to `{etag, ics, dirty, deleted}`, next to the collection tag,
//! sync-token and the sync window. It is loaded into memory as parsed
//! [`Calendar`]s (raw text is only kept for resources that do not parse) and
//! written atomically. `outbox.json` queues local operations; they are coalesced
//! (create+update = create, create+delete = nothing, update+delete = delete) and
//! replayed in order by [`super::sync`].
//!
//! Every local edit rewrites the whole `cache.json` (a few hundred KB for thousands of
//! events); that keeps the on-disk state consistent with a single rename.

use crate::error::{Error, Result};
use crate::event::{Calendar, Event};
use crate::store::write_atomic;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One cached resource.
#[derive(Clone, Debug)]
pub struct Entry {
    pub etag: Option<String>,
    /// Parsed content; `None` when the text did not parse (then `raw` holds it).
    pub cal: Option<Calendar>,
    pub raw: Option<String>,
    /// Local change not yet pushed.
    pub dirty: bool,
    /// Local delete not yet pushed (tombstone).
    pub deleted: bool,
    /// Bumped on every local edit; lets the sync detect edits made during a push.
    pub rev: u64,
}

impl Entry {
    pub fn text(&self) -> String {
        match (&self.cal, &self.raw) {
            (Some(c), _) => c.to_ics(),
            (None, Some(r)) => r.clone(),
            _ => String::new(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct DiskEntry {
    #[serde(default)]
    etag: Option<String>,
    ics: String,
    #[serde(default)]
    dirty: bool,
    #[serde(default)]
    deleted: bool,
}

/// Sync marks of the calendar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default)]
    pub ctag: Option<String>,
    #[serde(default)]
    pub sync_token: Option<String>,
    /// `(from, to)` unix seconds of the last full windowed sync.
    #[serde(default)]
    pub window: Option<(i64, i64)>,
    #[serde(default)]
    pub last_sync: i64,
    #[serde(default)]
    pub last_full_sync: i64,
    /// The server rejected sync-collection; use ctag/etag comparison.
    #[serde(default)]
    pub no_sync_collection: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct DiskCache {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    meta: Meta,
    #[serde(default)]
    resources: BTreeMap<String, DiskEntry>,
}

/// A pending operation. Bodies live in the cache entry of the same href.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Op {
    Create {
        href: String,
    },
    Update {
        href: String,
        if_match: Option<String>,
    },
    Delete {
        href: String,
        if_match: Option<String>,
    },
}

impl Op {
    pub fn href(&self) -> &str {
        match self {
            Op::Create { href } | Op::Update { href, .. } | Op::Delete { href, .. } => href,
        }
    }
}

/// Result of queueing an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queued {
    Queued,
    /// create+delete: nothing left to send.
    Cancelled,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outbox {
    #[serde(default)]
    pub ops: Vec<Op>,
}

impl Outbox {
    pub fn len(&self) -> usize {
        self.ops.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
    pub fn find(&self, href: &str) -> Option<&Op> {
        self.ops.iter().find(|o| o.href() == href)
    }
    pub fn remove(&mut self, href: &str) {
        self.ops.retain(|o| o.href() != href);
    }

    /// Queue `op`, merging with an earlier operation on the same href (in place, so
    /// the order of independent operations is kept).
    pub fn push(&mut self, op: Op) -> Queued {
        let Some(i) = self.ops.iter().position(|o| o.href() == op.href()) else {
            self.ops.push(op);
            return Queued::Queued;
        };
        let merged = match (&self.ops[i], op) {
            (Op::Create { .. }, Op::Update { .. }) | (Op::Create { .. }, Op::Create { .. }) => {
                return Queued::Queued
            }
            (Op::Create { .. }, Op::Delete { .. }) => {
                self.ops.remove(i);
                return Queued::Cancelled;
            }
            (Op::Update { if_match, .. }, Op::Delete { href, .. }) => Op::Delete {
                href,
                if_match: if_match.clone(),
            },
            (Op::Update { .. }, _) => return Queued::Queued,
            (Op::Delete { if_match, .. }, Op::Create { href }) => Op::Update {
                href,
                if_match: if_match.clone(),
            },
            (Op::Delete { .. }, _) => return Queued::Queued,
        };
        self.ops[i] = merged;
        Queued::Queued
    }
}

/// What a remote write did to the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Changed,
    Same,
}

/// Cache of one calendar.
pub struct Cache {
    dir: PathBuf,
    pub meta: Meta,
    pub outbox: Outbox,
    entries: BTreeMap<String, Entry>,
    generation: u64,
    snapshot: Option<(u64, Arc<Vec<Event>>)>,
    /// A corrupt file was set aside while loading.
    pub recovered: bool,
}

impl Cache {
    /// Load `<dir>/cache.json` and `<dir>/outbox.json` (missing = empty). A file that
    /// does not parse is renamed to `*.corrupt` and the cache starts empty.
    pub fn load(dir: &Path) -> Result<Cache> {
        let mut c = Cache {
            dir: dir.to_path_buf(),
            meta: Meta::default(),
            outbox: Outbox::default(),
            entries: BTreeMap::new(),
            generation: 1,
            snapshot: None,
            recovered: false,
        };
        let cp = dir.join("cache.json");
        match std::fs::read_to_string(&cp) {
            Ok(s) => match serde_json::from_str::<DiskCache>(&s) {
                Ok(d) => {
                    c.meta = d.meta;
                    for (href, e) in d.resources {
                        let (cal, raw) = match Calendar::parse(&e.ics) {
                            Ok(cal) => (Some(cal), None),
                            Err(_) => (None, Some(e.ics)),
                        };
                        c.entries.insert(
                            href,
                            Entry {
                                etag: e.etag,
                                cal,
                                raw,
                                dirty: e.dirty,
                                deleted: e.deleted,
                                rev: 1,
                            },
                        );
                    }
                }
                Err(_) => {
                    let _ = std::fs::rename(&cp, dir.join("cache.json.corrupt"));
                    c.recovered = true;
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let op = dir.join("outbox.json");
        match std::fs::read_to_string(&op) {
            Ok(s) => match serde_json::from_str::<Outbox>(&s) {
                Ok(o) => c.outbox = o,
                Err(_) => {
                    let _ = std::fs::rename(&op, dir.join("outbox.json.corrupt"));
                    c.recovered = true;
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        // Dirty entries without an outbox operation (interrupted write) get one back.
        let missing: Vec<(String, bool, Option<String>)> = c
            .entries
            .iter()
            .filter(|(h, e)| e.dirty && c.outbox.find(h).is_none())
            .map(|(h, e)| (h.clone(), e.deleted, e.etag.clone()))
            .collect();
        for (href, deleted, etag) in missing {
            let op = match (deleted, &etag) {
                (true, _) => Op::Delete {
                    href,
                    if_match: etag,
                },
                (false, None) => Op::Create { href },
                (false, Some(_)) => Op::Update {
                    href,
                    if_match: etag,
                },
            };
            c.outbox.ops.push(op);
        }
        Ok(c)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Write `cache.json` atomically.
    pub fn save(&self) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let mut d = DiskCache {
            version: 1,
            meta: self.meta.clone(),
            resources: BTreeMap::new(),
        };
        for (h, e) in &self.entries {
            d.resources.insert(
                h.clone(),
                DiskEntry {
                    etag: e.etag.clone(),
                    ics: e.text(),
                    dirty: e.dirty,
                    deleted: e.deleted,
                },
            );
        }
        let json = serde_json::to_vec(&d).map_err(|e| Error::Invalid(e.to_string()))?;
        write_atomic(&self.dir.join("cache.json"), &json)
    }

    /// Write `outbox.json` atomically.
    pub fn save_outbox(&self) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let json = serde_json::to_vec(&self.outbox).map_err(|e| Error::Invalid(e.to_string()))?;
        write_atomic(&self.dir.join("outbox.json"), &json)
    }

    /// Persist cache and outbox (outbox last: a crash between them is repaired by `load`).
    pub fn save_all(&self) -> Result<()> {
        self.save()?;
        self.save_outbox()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn get(&self, href: &str) -> Option<&Entry> {
        self.entries.get(href)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Entry)> {
        self.entries.iter()
    }

    /// Number of resources that are not locally deleted.
    pub fn live_count(&self) -> usize {
        self.entries.values().filter(|e| !e.deleted).count()
    }

    /// Resource holding the master or any override of `uid`.
    pub fn href_for_uid(&self, uid: &str) -> Option<String> {
        self.entries
            .iter()
            .find(|(_, e)| {
                !e.deleted
                    && e.cal
                        .as_ref()
                        .map(|c| c.events().any(|ev| ev.uid == uid))
                        .unwrap_or(false)
            })
            .map(|(h, _)| h.clone())
    }

    /// Events of all live resources, rebuilt only when the cache changed.
    pub fn events_snapshot(&mut self) -> (u64, Arc<Vec<Event>>) {
        if let Some((g, s)) = &self.snapshot {
            if *g == self.generation {
                return (*g, s.clone());
            }
        }
        let mut v = Vec::new();
        for e in self.entries.values().filter(|e| !e.deleted) {
            if let Some(c) = &e.cal {
                v.extend(c.events().cloned());
            }
        }
        let s = Arc::new(v);
        self.snapshot = Some((self.generation, s.clone()));
        (self.generation, s)
    }

    fn touch(&mut self) {
        self.generation += 1;
    }

    fn parsed(text: &str) -> (Option<Calendar>, Option<String>) {
        match Calendar::parse(text) {
            Ok(c) => (Some(c), None),
            Err(_) => (None, Some(text.to_string())),
        }
    }

    /// Store a server copy (clean). Does nothing to dirty entries unless `force`.
    pub fn remote_put(
        &mut self,
        href: &str,
        etag: Option<String>,
        text: &str,
        force: bool,
    ) -> Change {
        let existing = self.entries.get(href);
        if let Some(e) = existing {
            if (e.dirty || e.deleted) && !force {
                return Change::Same;
            }
        }
        let change = match existing {
            None => Change::Added,
            Some(e) if e.etag.is_some() && e.etag == etag => Change::Same,
            Some(_) => Change::Changed,
        };
        let (cal, raw) = Cache::parsed(text);
        let rev = existing.map(|e| e.rev + 1).unwrap_or(1);
        if force {
            self.outbox.remove(href);
        }
        self.entries.insert(
            href.to_string(),
            Entry {
                etag,
                cal,
                raw,
                dirty: false,
                deleted: false,
                rev,
            },
        );
        if change != Change::Same {
            self.touch();
        }
        change
    }

    /// Record only a new etag for a clean entry.
    pub fn set_etag(&mut self, href: &str, etag: Option<String>) {
        if let Some(e) = self.entries.get_mut(href) {
            e.etag = etag;
        }
    }

    /// Drop a resource unless it has a pending local change (`force` drops it anyway).
    pub fn remote_remove(&mut self, href: &str, force: bool) -> bool {
        match self.entries.get(href) {
            Some(e) if (e.dirty || e.deleted) && !force => false,
            Some(_) => {
                self.entries.remove(href);
                if force {
                    self.outbox.remove(href);
                }
                self.touch();
                true
            }
            None => false,
        }
    }

    /// Local create: entry plus `Create` op.
    pub fn local_create(&mut self, href: &str, cal: Calendar) {
        self.entries.insert(
            href.to_string(),
            Entry {
                etag: None,
                cal: Some(cal),
                raw: None,
                dirty: true,
                deleted: false,
                rev: 1,
            },
        );
        self.outbox.push(Op::Create {
            href: href.to_string(),
        });
        self.touch();
    }

    /// Local update of an existing resource.
    pub fn local_update(&mut self, href: &str, cal: Calendar) -> bool {
        let Some(e) = self.entries.get_mut(href) else {
            return false;
        };
        e.cal = Some(cal);
        e.raw = None;
        e.dirty = true;
        e.rev += 1;
        let op = Op::Update {
            href: href.to_string(),
            if_match: e.etag.clone(),
        };
        self.outbox.push(op);
        self.touch();
        true
    }

    /// Local delete: tombstone plus `Delete` op, or nothing at all for a resource
    /// that was never sent.
    pub fn local_delete(&mut self, href: &str) -> bool {
        let Some(e) = self.entries.get_mut(href) else {
            return false;
        };
        let etag = e.etag.clone();
        match self.outbox.push(Op::Delete {
            href: href.to_string(),
            if_match: etag,
        }) {
            Queued::Cancelled => {
                self.entries.remove(href);
            }
            Queued::Queued => {
                e.deleted = true;
                e.dirty = true;
                e.rev += 1;
            }
        }
        self.touch();
        true
    }

    /// A push succeeded for the entry as of `rev`. If it was edited again meanwhile it
    /// stays dirty and its operation becomes an update against the new etag.
    pub fn mark_pushed(&mut self, href: &str, rev: u64, etag: Option<String>) {
        let Some(e) = self.entries.get_mut(href) else {
            self.outbox.remove(href);
            return;
        };
        e.etag = etag.clone();
        if e.rev == rev {
            e.dirty = false;
            self.outbox.remove(href);
        } else {
            for o in self.outbox.ops.iter_mut().filter(|o| o.href() == href) {
                *o = Op::Update {
                    href: href.to_string(),
                    if_match: etag.clone(),
                };
            }
        }
    }

    /// A delete was acknowledged (or the server already lacked the resource).
    pub fn mark_deleted(&mut self, href: &str, rev: u64) {
        match self.entries.get(href) {
            Some(e) if e.rev == rev && e.deleted => {
                self.entries.remove(href);
                self.outbox.remove(href);
            }
            Some(_) => {}
            None => self.outbox.remove(href),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ics(uid: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//t//EN\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20261201T000000Z\r\nDTSTART:20261210T090000Z\r\nSUMMARY:S {uid}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
    }

    #[test]
    fn coalescing() {
        let mut o = Outbox::default();
        let h = |s: &str| s.to_string();
        o.push(Op::Create { href: h("/a") });
        o.push(Op::Update {
            href: h("/a"),
            if_match: None,
        });
        assert_eq!(o.ops, vec![Op::Create { href: h("/a") }]);
        assert_eq!(
            o.push(Op::Delete {
                href: h("/a"),
                if_match: None
            }),
            Queued::Cancelled
        );
        assert!(o.is_empty());
        o.push(Op::Update {
            href: h("/b"),
            if_match: Some(h("e1")),
        });
        o.push(Op::Create { href: h("/c") });
        o.push(Op::Update {
            href: h("/b"),
            if_match: Some(h("e2")),
        });
        o.push(Op::Delete {
            href: h("/b"),
            if_match: Some(h("e2")),
        });
        assert_eq!(
            o.ops[0],
            Op::Delete {
                href: h("/b"),
                if_match: Some(h("e1"))
            }
        );
        assert_eq!(o.ops[1], Op::Create { href: h("/c") });
    }

    #[test]
    fn roundtrip_and_flags() {
        let d = tempfile::tempdir().unwrap();
        let mut c = Cache::load(d.path()).unwrap();
        assert_eq!(
            c.remote_put("/c/a.ics", Some("\"1\"".into()), &ics("a"), false),
            Change::Added
        );
        assert_eq!(
            c.remote_put("/c/a.ics", Some("\"1\"".into()), &ics("a"), false),
            Change::Same
        );
        c.local_create("/c/b.ics", Calendar::parse(&ics("b")).unwrap());
        c.meta.sync_token = Some("tok".into());
        c.save_all().unwrap();
        let mut c2 = Cache::load(d.path()).unwrap();
        assert_eq!(c2.meta.sync_token.as_deref(), Some("tok"));
        assert_eq!(c2.live_count(), 2);
        assert_eq!(
            c2.outbox.ops,
            vec![Op::Create {
                href: "/c/b.ics".into()
            }]
        );
        assert!(c2.get("/c/b.ics").unwrap().dirty);
        assert_eq!(c2.events_snapshot().1.len(), 2);
        // dirty entries are not overwritten by the server copy
        assert_eq!(
            c2.remote_put("/c/b.ics", Some("\"9\"".into()), &ics("b"), false),
            Change::Same
        );
        assert!(!c2.remote_remove("/c/b.ics", false));
        assert_eq!(c2.href_for_uid("a").as_deref(), Some("/c/a.ics"));
        // delete of a never-sent resource leaves nothing behind
        assert!(c2.local_delete("/c/b.ics"));
        assert!(c2.outbox.is_empty() && c2.get("/c/b.ics").is_none());
    }

    #[test]
    fn edit_during_push_stays_dirty() {
        let d = tempfile::tempdir().unwrap();
        let mut c = Cache::load(d.path()).unwrap();
        c.local_create("/c/a.ics", Calendar::parse(&ics("a")).unwrap());
        let rev = c.get("/c/a.ics").unwrap().rev;
        c.local_update("/c/a.ics", Calendar::parse(&ics("a")).unwrap());
        c.mark_pushed("/c/a.ics", rev, Some("\"5\"".into()));
        assert!(c.get("/c/a.ics").unwrap().dirty);
        assert_eq!(
            c.outbox.ops,
            vec![Op::Update {
                href: "/c/a.ics".into(),
                if_match: Some("\"5\"".into())
            }]
        );
    }

    #[test]
    fn corrupt_file_is_set_aside() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("cache.json"), "{nope").unwrap();
        let c = Cache::load(d.path()).unwrap();
        assert!(c.recovered && d.path().join("cache.json.corrupt").exists());
    }
}
