//! The `CalDav` service end to end, through its background threads, against the fake server.
mod support;
use rosie_calendar::caldav::http::{NetError, Req, Resp, Transport};
use rosie_calendar::caldav::{CalDav, CalendarInfo, Options, ServiceEvent, TransportFactory};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::*;

fn fixed_now() -> i64 {
    now()
}

fn opts() -> Options {
    Options {
        now: fixed_now,
        ..Options::default()
    }
}

fn real_factory() -> TransportFactory {
    Arc::new(|allow| ureq_transport(allow).0)
}

fn failing_factory() -> TransportFactory {
    Arc::new(|_| Arc::new(FailingTransport(NetError::Connect)) as Arc<dyn Transport>)
}

struct Dirs {
    _t: tempfile::TempDir,
    base: PathBuf,
    local: PathBuf,
}

fn dirs() -> Dirs {
    let t = tempfile::tempdir().unwrap();
    let base = t.path().join("caldav");
    let local = t.path().join("local");
    Dirs { _t: t, base, local }
}

fn open(d: &Dirs, f: TransportFactory) -> CalDav {
    CalDav::open_with(&d.base, &d.local, f, opts()).unwrap()
}

/// Poll until `pick` accepts an event (all events seen are kept in `seen`).
fn wait_for<T>(
    svc: &CalDav,
    seen: &mut Vec<ServiceEvent>,
    mut pick: impl FnMut(&ServiceEvent) -> Option<T>,
) -> T {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        for e in svc.poll() {
            let r = pick(&e);
            seen.push(e);
            if let Some(r) = r {
                return r;
            }
        }
        assert!(Instant::now() < end, "timed out; saw {seen:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn add_account(svc: &CalDav, f: &Fake, seen: &mut Vec<ServiceEvent>) -> String {
    svc.start_add_account(&f.url("/"), USER, PASS, true);
    wait_for(svc, seen, |e| match e {
        ServiceEvent::AccountAdded(id) => Some(id.clone()),
        ServiceEvent::AccountError(err) => panic!("add failed: {err:?}"),
        _ => None,
    })
}

fn sync_and_wait(
    svc: &CalDav,
    seen: &mut Vec<ServiceEvent>,
) -> rosie_calendar::caldav::sync::SyncReport {
    assert!(svc.start_sync(None));
    wait_for(svc, seen, |e| {
        if let ServiceEvent::SyncDone(r) = e {
            Some(r.clone())
        } else {
            None
        }
    })
}

fn personal(svc: &CalDav) -> CalendarInfo {
    svc.calendars()
        .into_iter()
        .find(|c| c.name == "Personal & Co")
        .unwrap()
}

fn all_files(dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                v.extend(all_files(&e.path()));
            } else {
                v.push(e.path());
            }
        }
    }
    v
}

#[test]
fn add_sync_edit_push_end_to_end() {
    let f = Fake::start();
    f.put_event("s1", "Server one", "20261215T100000Z");
    f.put_event("s2", "Server two", "20270110T100000Z");
    let d = dirs();
    let svc = open(&d, real_factory());
    assert!(!svc.should_auto_sync(now()), "no accounts, nothing to sync");
    let mut seen = vec![];
    let acc = add_account(&svc, &f, &mut seen);
    assert!(seen.iter().any(|e| matches!(e, ServiceEvent::Progress(_))));
    assert_eq!(svc.accounts().len(), 1);
    assert_eq!(svc.accounts()[0].id, acc);
    let cals = svc.calendars();
    assert_eq!(cals.len(), 2);
    let p = personal(&svc);
    assert!(p.writable && p.visible && p.last_sync == 0 && p.event_count == 0);
    let work = svc
        .calendars()
        .into_iter()
        .find(|c| c.name == "Work")
        .unwrap();
    assert!(!work.writable);

    assert!(
        svc.should_auto_sync(now()),
        "first sync right after opening"
    );
    let rep = sync_and_wait(&svc, &mut seen);
    assert_eq!((rep.error.clone(), rep.added), (None, 2));
    assert!(seen.contains(&ServiceEvent::Changed));
    assert!(!svc.is_syncing());
    let p = personal(&svc);
    assert_eq!(
        (p.event_count, p.last_sync, p.last_error.clone()),
        (2, now(), None)
    );
    let snap = svc.events(&p.id).unwrap();
    assert_eq!(snap.events.len(), 2);
    let again = svc.events(&p.id).unwrap();
    assert!(
        Arc::ptr_eq(&snap.events, &again.events) && snap.generation == again.generation,
        "snapshot is cached"
    );
    assert!(!svc.should_auto_sync(now() + 60));
    assert!(svc.should_auto_sync(now() + 15 * 60));

    // local create: immediate, persisted, pending
    let ev = local_event("Dentist", "local-1");
    assert_eq!(svc.create_event(&p.id, &ev).unwrap(), "local-1");
    assert!(svc.events(&p.id).unwrap().generation != snap.generation);
    assert_eq!(svc.events(&p.id).unwrap().events.len(), 3);
    assert_eq!(personal(&svc).pending, 1);
    assert!(!f.has("local-1"));
    assert!(
        !svc.should_auto_sync(now() + 1) && svc.should_auto_sync(now() + 5),
        "a few seconds after the edit"
    );
    assert!(svc.create_event(&p.id, &ev).is_err(), "duplicate uid");
    let rep = sync_and_wait(&svc, &mut seen);
    assert_eq!((rep.error, rep.pushed), (None, 1));
    assert!(f.has("local-1"));
    assert_eq!(personal(&svc).pending, 0);

    // update and delete
    let mut ev2 = ev.clone();
    ev2.summary = "Dentist (moved)".into();
    svc.update_event(&p.id, &ev2).unwrap();
    sync_and_wait(&svc, &mut seen);
    assert_eq!(f.summary_of("local-1").as_deref(), Some("Dentist (moved)"));
    svc.delete_event(&p.id, "local-1").unwrap();
    assert_eq!(svc.events(&p.id).unwrap().events.len(), 2);
    sync_and_wait(&svc, &mut seen);
    assert!(!f.has("local-1"));
    assert!(svc.delete_event(&p.id, "nope").is_err());

    // read-only calendar refuses edits
    assert!(svc.create_event(&work.id, &local_event("x", "x1")).is_err());

    // server changes arrive
    f.edit_event("s1", "Server one edited");
    f.remove_event("s2");
    let rep = sync_and_wait(&svc, &mut seen);
    assert_eq!((rep.changed, rep.removed), (1, 1));
    let titles: Vec<String> = svc
        .events(&p.id)
        .unwrap()
        .events
        .iter()
        .map(|e| e.summary.clone())
        .collect();
    assert_eq!(titles, vec!["Server one edited"]);

    // hide, remove
    svc.set_visible(&work.id, false).unwrap();
    assert!(
        !svc.calendars()
            .iter()
            .find(|c| c.id == work.id)
            .unwrap()
            .visible
    );
    let svc2 = open(&d, real_factory());
    assert!(
        !svc2
            .calendars()
            .iter()
            .find(|c| c.id == work.id)
            .unwrap()
            .visible,
        "persisted"
    );
    svc2.remove_account(&acc).unwrap();
    assert!(svc2.accounts().is_empty() && svc2.calendars().is_empty());
    assert!(
        all_files(&d.base)
            .iter()
            .all(|p| p.file_name().unwrap() == "accounts.json"),
        "{:?}",
        all_files(&d.base)
    );
}

#[test]
fn offline_edits_survive_reopen_and_replay_later() {
    let f = Fake::start();
    f.put_event("s1", "Server one", "20261215T100000Z");
    let d = dirs();
    let id;
    {
        let svc = open(&d, real_factory());
        let mut seen = vec![];
        add_account(&svc, &f, &mut seen);
        sync_and_wait(&svc, &mut seen);
        id = personal(&svc).id;
        svc.create_event(&id, &local_event("Offline A", "off-a"))
            .unwrap();
        svc.create_event(&id, &local_event("Offline B", "off-b"))
            .unwrap();
        svc.delete_event(&id, "s1").unwrap();
    }
    {
        // reopened, still offline: the sync fails but nothing is lost
        let svc = open(&d, failing_factory());
        assert_eq!(personal(&svc).pending, 3);
        let mut seen = vec![];
        let rep = sync_and_wait(&svc, &mut seen);
        assert_eq!(rep.error, Some(NetError::Connect));
        assert!(personal(&svc).last_error.is_some());
        let titles: Vec<String> = svc
            .events(&id)
            .unwrap()
            .events
            .iter()
            .map(|e| e.summary.clone())
            .collect();
        assert_eq!(titles.len(), 2, "{titles:?}");
        assert!(!f.has("off-a") && f.has("s1"));
    }
    {
        let svc = open(&d, real_factory());
        assert_eq!(personal(&svc).pending, 3);
        let mut seen = vec![];
        let rep = sync_and_wait(&svc, &mut seen);
        assert_eq!((rep.error, rep.pushed), (None, 3));
        assert!(f.has("off-a") && f.has("off-b") && !f.has("s1"));
        assert_eq!(personal(&svc).pending, 0);
        assert_eq!(personal(&svc).last_error, None);
    }
}

struct Gate {
    inner: Arc<dyn Transport>,
    hold: Arc<AtomicBool>,
    entered: Arc<AtomicBool>,
}

impl Transport for Gate {
    fn request(&self, req: &Req) -> Result<Resp, NetError> {
        if self.hold.load(Ordering::SeqCst) {
            self.entered.store(true, Ordering::SeqCst);
            while self.hold.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        self.inner.request(req)
    }
}

#[test]
fn edits_made_during_a_running_sync_are_kept() {
    let f = Fake::start();
    f.put_event("s1", "Server one", "20261215T100000Z");
    let d = dirs();
    let hold = Arc::new(AtomicBool::new(false));
    let entered = Arc::new(AtomicBool::new(false));
    let (h2, e2) = (hold.clone(), entered.clone());
    let factory: TransportFactory = Arc::new(move |allow| {
        Arc::new(Gate {
            inner: ureq_transport(allow).0,
            hold: h2.clone(),
            entered: e2.clone(),
        }) as Arc<dyn Transport>
    });
    let svc = open(&d, factory);
    let mut seen = vec![];
    add_account(&svc, &f, &mut seen);
    sync_and_wait(&svc, &mut seen);
    let id = personal(&svc).id;

    f.put_event("s2", "Server two", "20270110T100000Z");
    f.edit_event("s1", "Server one edited");
    hold.store(true, Ordering::SeqCst);
    assert!(svc.start_sync(None));
    assert!(!svc.start_sync(None), "only one worker at a time");
    let end = Instant::now() + Duration::from_secs(10);
    while !entered.load(Ordering::SeqCst) {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(2));
    }
    // the worker is inside a network call: the UI thread can still edit and read
    svc.create_event(&id, &local_event("During sync", "during"))
        .unwrap();
    assert_eq!(svc.events(&id).unwrap().events.len(), 2);
    hold.store(false, Ordering::SeqCst);
    let rep = wait_for(&svc, &mut seen, |e| {
        if let ServiceEvent::SyncDone(r) = e {
            Some(r.clone())
        } else {
            None
        }
    });
    assert_eq!(rep.error, None);
    let mut titles: Vec<String> = svc
        .events(&id)
        .unwrap()
        .events
        .iter()
        .map(|e| e.summary.clone())
        .collect();
    titles.sort();
    assert_eq!(
        titles,
        vec!["During sync", "Server one edited", "Server two"]
    );
    assert_eq!(personal(&svc).pending, 1);
    assert!(
        svc.should_auto_sync(now() + 5),
        "the edit made during the sync schedules another one"
    );
    let rep = sync_and_wait(&svc, &mut seen);
    assert_eq!((rep.error, rep.pushed), (None, 1));
    assert!(f.has("during"));
}

#[test]
fn password_is_stored_privately_and_never_leaks() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fake::start();
    let d = dirs();
    let svc = open(&d, real_factory());
    let mut seen = vec![];
    let acc = add_account(&svc, &f, &mut seen);
    sync_and_wait(&svc, &mut seen);
    let sec = d.base.join("secrets").join(format!("{acc}.secret"));
    assert_eq!(std::fs::read_to_string(&sec).unwrap(), PASS);
    assert_eq!(
        std::fs::metadata(&sec).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(d.base.join("secrets"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    // not in any other file, not in Debug output, not in events
    for p in all_files(&d.base) {
        if p != sec {
            assert!(
                !std::fs::read_to_string(&p)
                    .unwrap_or_default()
                    .contains(PASS),
                "{p:?}"
            );
        }
    }
    let accounts_json = std::fs::read_to_string(d.base.join("accounts.json")).unwrap();
    assert!(accounts_json.contains("alice") && !accounts_json.contains(PASS));
    assert!(!format!("{:?} {:?} {:?}", svc.accounts(), svc.calendars(), seen).contains(PASS));
    // no temp files left behind next to the secret
    assert_eq!(
        std::fs::read_dir(d.base.join("secrets")).unwrap().count(),
        1
    );
    svc.remove_account(&acc).unwrap();
    assert!(!sec.exists());
}

#[test]
fn add_account_failures_are_reported_and_save_nothing() {
    let f = Fake::start();
    let d = dirs();
    let svc = open(&d, real_factory());
    let mut seen = vec![];
    let mut attempt = |input: String, user: &str, pass: &str, http: bool| -> NetError {
        svc.start_add_account(&input, user, pass, http);
        wait_for(&svc, &mut seen, |e| {
            if let ServiceEvent::AccountError(err) = e {
                Some(err.clone())
            } else {
                None
            }
        })
    };
    assert_eq!(attempt(f.url("/"), USER, "wrong", true), NetError::Auth);
    assert_eq!(
        attempt(f.url("/"), USER, PASS, false),
        NetError::InsecureNotAllowed
    );
    assert_eq!(
        attempt("me@gmail.com".into(), "me@gmail.com", "x", true),
        NetError::GoogleUnsupported
    );
    assert!(
        matches!(attempt(f.url("/"), "", PASS, true), NetError::BadInput(_)),
        "user name is required"
    );
    drop(attempt);
    assert!(svc.accounts().is_empty());
    assert!(all_files(&d.base).is_empty(), "{:?}", all_files(&d.base));
}

#[test]
fn test_connection_saves_nothing_and_duplicates_are_refused() {
    let f = Fake::start();
    let d = dirs();
    let mut o = opts();
    o.discover
        .domain_overrides
        .insert("example.test".into(), f.url("/.well-known/caldav"));
    let svc = CalDav::open_with(&d.base, &d.local, real_factory(), o).unwrap();
    let mut seen = vec![];
    svc.start_test("alice@example.test", USER, PASS, true);
    let names = wait_for(&svc, &mut seen, |e| {
        if let ServiceEvent::TestOk(n) = e {
            Some(n.clone())
        } else {
            None
        }
    });
    assert_eq!(names, vec!["Personal & Co", "Work"]);
    assert!(svc.accounts().is_empty() && all_files(&d.base).is_empty());
    // e-mail input with an empty user name uses the address as user name, which the fake rejects
    svc.start_add_account("alice@example.test", "", PASS, true);
    let err = wait_for(&svc, &mut seen, |e| {
        if let ServiceEvent::AccountError(err) = e {
            Some(err.clone())
        } else {
            None
        }
    });
    assert_eq!(err, NetError::Auth);
    // by e-mail with the right user name
    svc.start_add_account("alice@example.test", USER, PASS, true);
    wait_for(&svc, &mut seen, |e| {
        matches!(e, ServiceEvent::AccountAdded(_)).then_some(())
    });
    assert_eq!(svc.accounts()[0].label, "alice@example.test");
    svc.start_add_account(&f.url("/"), USER, PASS, true);
    let err = wait_for(&svc, &mut seen, |e| {
        if let ServiceEvent::AccountError(err) = e {
            Some(err.clone())
        } else {
            None
        }
    });
    assert!(matches!(err, NetError::Protocol(_)), "{err:?}");
    assert_eq!(svc.accounts().len(), 1);
}

fn paris_event(uid: &str) -> rosie_calendar::event::Event {
    let text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//t//EN\r\nBEGIN:VEVENT\r\nUID:@@\r\nDTSTART;TZID=Europe/Paris:20261215T100000\r\nDTEND;TZID=Europe/Paris:20261215T110000\r\nSUMMARY:Paris\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n".replace("@@", uid);
    let cal = rosie_calendar::event::Calendar::parse(&text).unwrap();
    let ev = cal.events().next().unwrap().clone();
    ev
}

#[test]
fn set_tz_adds_vtimezone_and_stamps() {
    let Some(tz) = rosie_calendar::tz::Tz::iana("Europe/Paris") else {
        eprintln!("no zoneinfo on this host: skipped");
        return;
    };
    let f = Fake::start();
    let d = dirs();
    let svc = open(&d, real_factory());
    let mut seen = vec![];
    add_account(&svc, &f, &mut seen);
    sync_and_wait(&svc, &mut seen);
    let id = personal(&svc).id;
    // without set_tz: saved as given
    svc.create_event(&id, &paris_event("plain")).unwrap();
    svc.set_tz(Arc::new(tz));
    svc.create_event(&id, &paris_event("paris1")).unwrap();
    sync_and_wait(&svc, &mut seen);
    let plain = f.raw(&f.path_of("plain").unwrap()).unwrap();
    assert!(!plain.contains("BEGIN:VTIMEZONE"));
    let text = f.raw(&f.path_of("paris1").unwrap()).unwrap();
    assert!(
        text.contains("BEGIN:VTIMEZONE") && text.contains("TZID:Europe/Paris"),
        "{text}"
    );
    assert!(text.contains("DTSTAMP:20261210T120000Z"), "{text}");
    assert!(!text.contains("LAST-MODIFIED"));
    // update refreshes DTSTAMP and sets LAST-MODIFIED (replacing an old one)
    let mut ev = svc
        .events(&id)
        .unwrap()
        .events
        .iter()
        .find(|e| e.uid == "paris1")
        .unwrap()
        .clone();
    ev.summary = "Paris 2".into();
    svc.update_event(&id, &ev).unwrap();
    svc.update_event(&id, &ev).unwrap();
    sync_and_wait(&svc, &mut seen);
    let text = f.raw(&f.path_of("paris1").unwrap()).unwrap();
    assert_eq!(
        text.matches("LAST-MODIFIED:20261210T120000Z").count(),
        1,
        "{text}"
    );
    assert_eq!(text.matches("BEGIN:VTIMEZONE").count(), 1);
}

#[test]
fn register_timezones_resolves_custom_tzids() {
    let f = Fake::start();
    let text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//t//EN\r\nBEGIN:VTIMEZONE\r\nTZID:Custom Zone\r\nBEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nTZOFFSETFROM:+0300\r\nTZOFFSETTO:+0300\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:c1\r\nDTSTAMP:20261201T000000Z\r\nDTSTART;TZID=Custom Zone:20261215T100000\r\nSUMMARY:Custom\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    f.put_raw(&format!("{CAL}c1.ics"), text);
    let d = dirs();
    let svc = open(&d, real_factory());
    let mut seen = vec![];
    add_account(&svc, &f, &mut seen);
    let tz = rosie_calendar::tz::Tz::fixed(0);
    assert!(!tz.is_known("Custom Zone"));
    sync_and_wait(&svc, &mut seen);
    assert_eq!(
        svc.calendars().iter().map(|c| c.event_count).sum::<usize>(),
        1
    );
    svc.register_timezones(&tz);
    assert!(tz.is_known("Custom Zone"));
}
