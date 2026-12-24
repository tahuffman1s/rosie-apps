//! Event store: one `.ics` file per event (`<uid>.ics`) in a directory.
//!
//! Files may hold several VEVENTs (a recurring master plus RECURRENCE-ID
//! overrides) and unknown components; those are preserved on update. Writes are
//! atomic (temp file, fsync, rename). Files that fail to parse are skipped and
//! listed in `warnings()`, never modified.

use crate::civil::Ndt;
use crate::error::{Error, Result};
use crate::event::{generate_uid, Calendar, Event, Item};
use crate::expand::{expand_all, Occurrence};
use crate::tz::Tz;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Default location on the device.
pub const DEVICE_DEFAULT_DIR: &str = "/mnt/ext1/eros/calendar";

struct Loaded {
    path: PathBuf,
    cal: Calendar,
}

pub struct Store {
    dir: PathBuf,
    files: Vec<Loaded>,
    warnings: Vec<(PathBuf, String)>,
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn now_utc() -> Ndt {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    Ndt(s)
}

/// File-name-safe encoding of a UID: bytes outside `[A-Za-z0-9._@-]` (and a
/// leading dot) become `_XX` hex.
pub fn uid_to_filename(uid: &str) -> Result<String> {
    if uid.is_empty() || uid.len() > 200 {
        return Err(Error::Invalid("UID must be 1..200 bytes".into()));
    }
    let mut s = String::new();
    for (i, b) in uid.bytes().enumerate() {
        let ok = b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'@' | b'-');
        if ok && !(i == 0 && b == b'.') && b != b'_' {
            s.push(b as char);
        } else {
            s.push_str(&format!("_{b:02X}"));
        }
    }
    s.push_str(".ics");
    Ok(s)
}

impl Store {
    /// Open (creating the directory if needed) and load all `.ics` files.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Store> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        let mut s = Store {
            dir,
            files: vec![],
            warnings: vec![],
        };
        s.refresh()?;
        Ok(s)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Files that could not be read or parsed at the last refresh.
    pub fn warnings(&self) -> &[(PathBuf, String)] {
        &self.warnings
    }

    /// Rescan the directory (e.g. after a sync or USB transfer).
    pub fn refresh(&mut self) -> Result<()> {
        self.files.clear();
        self.warnings.clear();
        let mut paths: Vec<PathBuf> = Vec::new();
        for ent in fs::read_dir(&self.dir)? {
            let p = ent?.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let is_ics = p
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ics"));
            if is_ics && !name.starts_with('.') && p.is_file() {
                paths.push(p);
            }
        }
        paths.sort();
        for p in paths {
            match fs::read(&p) {
                Err(e) => self.warnings.push((p, e.to_string())),
                Ok(bytes) => match Calendar::parse_bytes(&bytes) {
                    Err(e) => self.warnings.push((p, e.to_string())),
                    Ok(cal) => {
                        if cal.events().next().is_some() {
                            self.files.push(Loaded { path: p, cal });
                        }
                    }
                },
            }
        }
        Ok(())
    }

    /// All events (masters and overrides), cloned.
    pub fn events(&self) -> Vec<Event> {
        self.files
            .iter()
            .flat_map(|f| f.cal.events().cloned())
            .collect()
    }

    fn find(&self, uid: &str) -> Option<usize> {
        self.files
            .iter()
            .position(|f| f.cal.events().any(|e| e.uid == uid))
    }

    /// The master (non-override) event with this UID.
    pub fn get(&self, uid: &str) -> Option<Event> {
        let f = &self.files[self.find(uid)?];
        f.cal
            .events()
            .find(|e| e.uid == uid && e.recurrence_id.is_none())
            .or_else(|| f.cal.events().find(|e| e.uid == uid))
            .cloned()
    }

    /// Register every VTIMEZONE of the loaded files with `tz` (call after `open` and
    /// `refresh` so TZIDs defined only by their file resolve).
    pub fn register_timezones(&self, tz: &Tz) {
        for f in &self.files {
            f.cal.register_timezones(tz);
        }
    }

    /// `create`, then make sure the new file defines the VTIMEZONEs it uses
    /// (generated from `tz`'s rules for IANA zones).
    pub fn create_with_tz(&mut self, ev: Event, tz: &Tz) -> Result<String> {
        self.create_inner(ev, Some(tz))
    }

    /// `update` that also adds missing VTIMEZONEs for the file's zones.
    pub fn update_with_tz(&mut self, ev: &Event, tz: &Tz) -> Result<()> {
        self.update_inner(ev, Some(tz))
    }

    /// Add a new event. An empty UID is replaced by a fresh one. Returns the UID.
    pub fn create(&mut self, ev: Event) -> Result<String> {
        self.create_inner(ev, None)
    }

    fn create_inner(&mut self, mut ev: Event, tz: Option<&Tz>) -> Result<String> {
        if ev.uid.is_empty() {
            ev.uid = generate_uid();
        }
        if self.find(&ev.uid).is_some() {
            return Err(Error::Exists(ev.uid));
        }
        let path = self.dir.join(uid_to_filename(&ev.uid)?);
        if path.exists() {
            return Err(Error::Exists(path.display().to_string()));
        }
        ev.dtstamp.get_or_insert_with(now_utc);
        let uid = ev.uid.clone();
        let mut cal = Calendar::new();
        cal.items.push(Item::Event(Box::new(ev)));
        if let Some(tz) = tz {
            cal.ensure_timezones(tz);
        }
        write_atomic(&path, cal.to_ics().as_bytes())?;
        self.files.push(Loaded { path, cal });
        Ok(uid)
    }

    /// Replace the stored event with the same UID (and RECURRENCE-ID).
    pub fn update(&mut self, ev: &Event) -> Result<()> {
        self.update_inner(ev, None)
    }

    fn update_inner(&mut self, ev: &Event, tz: Option<&Tz>) -> Result<()> {
        let i = self
            .find(&ev.uid)
            .ok_or_else(|| Error::NotFound(ev.uid.clone()))?;
        let mut cal = self.files[i].cal.clone();
        let slot = cal
            .items
            .iter_mut()
            .find(|it| matches!(it, Item::Event(e) if e.uid == ev.uid && e.recurrence_id == ev.recurrence_id))
            .ok_or_else(|| Error::NotFound(format!("{} (recurrence)", ev.uid)))?;
        let mut new = ev.clone();
        new.dtstamp = Some(now_utc());
        *slot = Item::Event(Box::new(new));
        if let Some(tz) = tz {
            cal.ensure_timezones(tz);
        }
        write_atomic(&self.files[i].path, cal.to_ics().as_bytes())?;
        self.files[i].cal = cal;
        Ok(())
    }

    /// Delete the whole file holding this UID.
    pub fn delete(&mut self, uid: &str) -> Result<()> {
        let i = self
            .find(uid)
            .ok_or_else(|| Error::NotFound(uid.to_string()))?;
        fs::remove_file(&self.files[i].path)?;
        self.files.remove(i);
        Ok(())
    }

    /// Occurrences overlapping the local range [rs, re).
    pub fn occurrences(&self, rs: Ndt, re: Ndt, tz: &Tz) -> Vec<Occurrence> {
        expand_all(&self.events(), rs, re, tz)
    }
}

/// Write via a dot-prefixed temp file in the same directory, fsync, rename.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("x");
    let tmp = dir.join(format!(
        ".{name}.tmp{}-{}",
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let res = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(res?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::civil::Date;
    use crate::event::When;
    use crate::rrule::{Freq, Rrule};

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "rosie-cal-{}-{}-{}",
            name,
            std::process::id(),
            TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        p
    }
    fn dt(d: u8, h: u32) -> When {
        When::Floating(Ndt::from_parts(Date::ymd(2026, 12, d), h, 0, 0))
    }

    #[test]
    fn filename_encoding() {
        assert_eq!(uid_to_filename("abc@x.org").unwrap(), "abc@x.org.ics");
        assert_eq!(uid_to_filename("../a b").unwrap(), "_2E._2Fa_20b.ics");
        assert_eq!(uid_to_filename("a_b").unwrap(), "a_5Fb.ics");
        assert!(uid_to_filename("").is_err());
    }

    #[test]
    fn crud_roundtrip_and_reopen() {
        let dir = tmp("crud");
        let mut s = Store::open(&dir).unwrap();
        let mut e = Event::new("Lunch", dt(9, 12), Some(dt(9, 13)));
        e.description = "with, commas; and\nnewline".into();
        let uid = s.create(e.clone()).unwrap();
        assert!(dir.join(uid_to_filename(&uid).unwrap()).exists());
        assert!(matches!(s.create(e.clone()), Err(Error::Exists(_))));

        let mut got = s.get(&uid).unwrap();
        assert_eq!(got.summary, "Lunch");
        assert_eq!(got.description, e.description);
        got.summary = "Dinner".into();
        s.update(&got).unwrap();

        let s2 = Store::open(&dir).unwrap();
        assert_eq!(s2.get(&uid).unwrap().summary, "Dinner");
        assert_eq!(s2.events().len(), 1);

        let mut s2 = s2;
        s2.delete(&uid).unwrap();
        assert!(s2.get(&uid).is_none());
        assert!(matches!(s2.delete(&uid), Err(Error::NotFound(_))));
        assert_eq!(Store::open(&dir).unwrap().events().len(), 0);
        // no stray temp files
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_foreign_files_and_preserves_siblings() {
        let dir = tmp("foreign");
        fs::create_dir_all(&dir).unwrap();
        let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTIMEZONE\r\nTZID:X\r\nEND:VTIMEZONE\r\n\
BEGIN:VEVENT\r\nUID:m1\r\nDTSTART:20261201T100000Z\r\nRRULE:FREQ=DAILY;COUNT=3\r\nSUMMARY:m\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:m1\r\nRECURRENCE-ID:20261202T100000Z\r\nDTSTART:20261202T110000Z\r\nSUMMARY:o\r\nEND:VEVENT\r\n\
END:VCALENDAR\r\n";
        fs::write(dir.join("some-name.ics"), ics).unwrap();
        fs::write(
            dir.join("broken.ics"),
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nEND:VCALENDAR\n",
        )
        .unwrap();
        fs::write(dir.join("notes.txt"), "hi").unwrap();
        let mut s = Store::open(&dir).unwrap();
        assert_eq!(s.events().len(), 2);
        let (rs, re) = (
            Date::ymd(2026, 12, 1).midnight(),
            Date::ymd(2026, 12, 10).midnight(),
        );
        let occ = s.occurrences(rs, re, &Tz::fixed(0));
        assert_eq!(occ.len(), 3);
        assert_eq!(occ[1].summary, "o");

        let mut m = s.get("m1").unwrap();
        assert!(m.recurrence_id.is_none());
        m.summary = "master2".into();
        s.update(&m).unwrap();
        let text = fs::read_to_string(dir.join("some-name.ics")).unwrap();
        assert!(
            text.contains("BEGIN:VTIMEZONE")
                && text.contains("SUMMARY:o")
                && text.contains("SUMMARY:master2")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recurring_through_store() {
        let dir = tmp("rec");
        let mut s = Store::open(&dir).unwrap();
        let mut e = Event::new("Standup", dt(7, 9), None);
        let mut r = Rrule::new(Freq::Weekly);
        r.count = Some(3);
        e.rrule = Some(r);
        s.create(e).unwrap();
        let occ = s.occurrences(
            Date::ymd(2026, 12, 1).midnight(),
            Date::ymd(2027, 1, 31).midnight(),
            &Tz::fixed(0),
        );
        assert_eq!(occ.len(), 3);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_zoned_events_with_a_vtimezone_once() {
        let dir = tmp("vtz");
        let mut s = Store::open(&dir).unwrap();
        let tz = Tz::iana_in("Europe/Paris", None).unwrap();
        let local = Ndt::from_parts(Date::ymd(2026, 7, 1), 9, 0, 0);
        let start = tz.when_for_local(local, None, false);
        let mut e = Event::new("Zoned", start, None);
        let uid = s.create_with_tz(e.clone(), &tz).unwrap();
        let path = dir.join(uid_to_filename(&uid).unwrap());
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("DTSTART;TZID=Europe/Paris:20260701T090000"),
            "{text}"
        );
        assert_eq!(text.matches("BEGIN:VTIMEZONE").count(), 1);
        assert!(text.contains("BEGIN:STANDARD") && text.contains("BEGIN:DAYLIGHT"));
        // updating does not duplicate it
        e = s.get(&uid).unwrap();
        e.summary = "Zoned 2".into();
        s.update_with_tz(&e, &tz).unwrap();
        assert_eq!(
            fs::read_to_string(&path)
                .unwrap()
                .matches("BEGIN:VTIMEZONE")
                .count(),
            1
        );
        // a plain create/update never adds one; a zone without DST gets STANDARD only
        let mut cal = Calendar::new();
        assert!(cal.ensure_vtimezone(&tz, "Asia/Tokyo"));
        assert!(!cal.ensure_vtimezone(&tz, "Asia/Tokyo"));
        assert!(!cal.ensure_vtimezone(&tz, "Not/AZone"));
        assert!(!cal.to_ics().contains("DAYLIGHT"));
        // zones defined in the file register with the resolver
        let fresh = Tz::fixed(0);
        Store::open(&dir).unwrap().register_timezones(&fresh);
        assert!(fresh.is_known("Europe/Paris"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_missing_is_error() {
        let dir = tmp("miss");
        let mut s = Store::open(&dir).unwrap();
        let e = Event::new("x", dt(1, 1), None);
        assert!(matches!(s.update(&e), Err(Error::NotFound(_))));
        let _ = fs::remove_dir_all(&dir);
    }
}
