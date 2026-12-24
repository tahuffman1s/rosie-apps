//! The bridge to the CalDAV service: calendar numbering, the merged event list and the
//! sync status line. No drawing here.
//!
//! Calendar numbers: 0 is Local (the events folder), remote calendars are 1.. in the
//! order of `CalDav::calendars()`. The merged list keeps the local events first
//! (`local_n` of them) and then the events of every visible remote calendar with
//! `Event::cal` set; it is rebuilt only when a snapshot generation, the calendar set or
//! its visibility changed.

use crate::caldav::accounts::Account;
use crate::caldav::http::NetError;
use crate::caldav::{CalDav, CalendarInfo, Snapshot};
use crate::civil::Ndt;
use crate::event::Event;
use crate::tz::Tz;
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};

pub type Warm = Vec<(CalendarInfo, Option<Snapshot>)>;

#[derive(Default)]
pub struct Remote {
    pub svc: Option<CalDav>,
    pub infos: Vec<CalendarInfo>,
    pub accounts: Vec<Account>,
    pub warm: Option<Receiver<Warm>>,
    pub warmed: bool,
    pub progress: Option<String>,
    pub last_error: Option<NetError>,
    /// (calendar id, generation) of what the merged list holds.
    key: Vec<(String, u64)>,
}

/// Start loading the caches in the background (`calendars()` parses them all).
pub fn start_warm(svc: &CalDav) -> Receiver<Warm> {
    let (tx, rx) = std::sync::mpsc::channel();
    let svc = svc.clone();
    std::thread::spawn(move || {
        let out: Warm = svc
            .calendars()
            .into_iter()
            .map(|i| {
                let snap = if i.visible { svc.events(&i.id) } else { None };
                (i, snap)
            })
            .collect();
        let _ = tx.send(out);
    });
    rx
}

impl Remote {
    pub fn new(svc: Option<CalDav>) -> Remote {
        let mut r = Remote {
            svc,
            ..Remote::default()
        };
        match &r.svc {
            Some(s) if !s.accounts().is_empty() => r.warm = Some(start_warm(s)),
            _ => r.warmed = true,
        }
        r.accounts = r.svc.as_ref().map(|s| s.accounts()).unwrap_or_default();
        r
    }

    pub fn has_accounts(&self) -> bool {
        !self.accounts.is_empty()
    }

    /// Non-blocking check of the warm-up thread. Returns the result once.
    pub fn take_warm(&mut self) -> Option<Warm> {
        let rx = self.warm.as_ref()?;
        match rx.try_recv() {
            Ok(w) => {
                self.warm = None;
                self.warmed = true;
                Some(w)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.warm = None;
                self.warmed = true;
                Some(vec![])
            }
        }
    }

    /// Blocking variant of `take_warm`, bounded by `timeout`: for screens that need the
    /// calendar list (the editor's Calendar row, opening a remote event) before the
    /// background warm-up has delivered it. Loading the caches is local disk work only.
    pub fn wait_warm(&mut self, timeout: std::time::Duration) -> Option<Warm> {
        let rx = self.warm.as_ref()?;
        match rx.recv_timeout(timeout) {
            Ok(w) => {
                self.warm = None;
                self.warmed = true;
                Some(w)
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                self.warm = None;
                self.warmed = true;
                Some(vec![])
            }
        }
    }

    /// Calendar number (>= 1) of a calendar id.
    pub fn cal_of(&self, id: &str) -> Option<u32> {
        self.infos
            .iter()
            .position(|i| i.id == id)
            .map(|p| p as u32 + 1)
    }

    pub fn info(&self, cal: u32) -> Option<&CalendarInfo> {
        (cal as usize)
            .checked_sub(1)
            .and_then(|i| self.infos.get(i))
    }

    pub fn id_of(&self, cal: u32) -> Option<String> {
        self.info(cal).map(|i| i.id.clone())
    }

    pub fn name_of(&self, cal: u32) -> String {
        if cal == 0 {
            "Local".into()
        } else {
            self.info(cal).map(|i| i.name.clone()).unwrap_or_default()
        }
    }

    /// Local plus at least one visible remote calendar.
    pub fn multi(&self) -> bool {
        self.infos.iter().any(|i| i.visible)
    }

    /// Calendars an event can be created in: Local and the writable visible remotes.
    pub fn targets(&self) -> Vec<u32> {
        let mut t = vec![0];
        t.extend(
            self.infos
                .iter()
                .enumerate()
                .filter(|(_, i)| i.writable && i.visible)
                .map(|(k, _)| k as u32 + 1),
        );
        t
    }

    pub fn pending(&self) -> usize {
        self.infos.iter().map(|i| i.pending).sum()
    }

    /// Re-read the calendar list and rebuild the remote part of `merged` if needed.
    /// `prefetched` holds snapshots already loaded (warm-up). Returns whether `merged`
    /// changed.
    pub fn refresh(
        &mut self,
        merged: &mut Vec<Event>,
        local_n: usize,
        mut prefetched: BTreeMap<String, Snapshot>,
        tz: &Tz,
    ) -> bool {
        let Some(svc) = self.svc.clone() else {
            return false;
        };
        self.accounts = svc.accounts();
        let infos = svc.calendars();
        self.set_infos(infos, merged, local_n, &mut prefetched, tz)
    }

    pub fn set_infos(
        &mut self,
        infos: Vec<CalendarInfo>,
        merged: &mut Vec<Event>,
        local_n: usize,
        pre: &mut BTreeMap<String, Snapshot>,
        tz: &Tz,
    ) -> bool {
        let Some(svc) = self.svc.clone() else {
            return false;
        };
        self.infos = infos;
        let mut snaps: Vec<(u32, Snapshot)> = vec![];
        let mut key = vec![];
        for (k, i) in self.infos.iter().enumerate().filter(|(_, i)| i.visible) {
            if let Some(s) = pre.remove(&i.id).or_else(|| svc.events(&i.id)) {
                key.push((format!("{k}:{}", i.id), s.generation));
                snaps.push((k as u32 + 1, s));
            }
        }
        if key == self.key && merged.len() >= local_n {
            return false;
        }
        self.key = key;
        merged.truncate(local_n);
        for (cal, s) in snaps {
            merged.extend(s.events.iter().map(|e| {
                let mut e = e.clone();
                e.cal = cal;
                e
            }));
        }
        super::tzshim::register_timezones(&svc, tz);
        true
    }

    /// The footer line: "Synced 10:42", "Syncing...", "Offline - 2 changes waiting",
    /// the last error, or None without accounts.
    pub fn status_line(&self, syncing: bool, now: i64, tz: &Tz) -> Option<String> {
        if !self.has_accounts() {
            return None;
        }
        if syncing {
            return Some(
                self.progress
                    .clone()
                    .unwrap_or_else(|| "Syncing\u{2026}".into()),
            );
        }
        let pending = self.pending();
        let waiting = |n: usize| format!("{n} change{} waiting", if n == 1 { "" } else { "s" });
        if let Some(e) = &self.last_error {
            return Some(if e.is_transient() {
                if pending > 0 {
                    format!("Offline \u{2014} {}", waiting(pending))
                } else {
                    "Offline".into()
                }
            } else {
                e.message_at(now)
            });
        }
        if let Some(e) = self.infos.iter().find_map(|i| i.last_error.clone()) {
            return Some(e);
        }
        if pending > 0 {
            return Some(waiting(pending));
        }
        let last = self
            .infos
            .iter()
            .filter(|i| i.visible)
            .map(|i| i.last_sync)
            .max()
            .unwrap_or(0);
        Some(if last == 0 {
            "Not synced yet".into()
        } else {
            format!("Synced {}", hhmm(last, tz))
        })
    }
}

pub fn hhmm(unix: i64, tz: &Tz) -> String {
    let (h, m, _) = tz.utc_to_local(Ndt(unix)).hms();
    super::clock(h as i64 * 60 + m as i64)
}
