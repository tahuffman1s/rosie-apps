//! Integration test against a real Radicale server. Skipped unless `RADICALE_URL`
//! is set (for example `RADICALE_URL=http://127.0.0.1:5232/`); the server must accept
//! the user `tester` with password `secretpw` and may be a throw-away instance.
mod support;
use rosie_calendar::caldav::http::{NetError, Req, Resp, Transport};
use rosie_calendar::caldav::sync::SyncReport;
use rosie_calendar::caldav::util::{fmt_utc, now_unix};
use rosie_calendar::caldav::{CalDav, Options, ServiceEvent, TransportFactory};
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::*;

const USER_R: &str = "tester";
const PASS_R: &str = "secretpw";

/// Sends everything to another port (a closed one = the network is gone).
struct Rewrite {
    inner: Arc<dyn Transport>,
    from: String,
    to: String,
}
impl Transport for Rewrite {
    fn request(&self, r: &Req) -> Result<Resp, NetError> {
        let mut r = r.clone();
        r.url = r.url.replace(&self.from, &self.to);
        self.inner.request(&r)
    }
}

fn wait<T>(svc: &CalDav, mut pick: impl FnMut(&ServiceEvent) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        for e in svc.poll() {
            if let ServiceEvent::AccountError(err) = &e {
                panic!("account error: {err:?}");
            }
            if let Some(r) = pick(&e) {
                return r;
            }
        }
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn sync(svc: &CalDav) -> SyncReport {
    assert!(svc.start_sync(None));
    wait(svc, |e| {
        if let ServiceEvent::SyncDone(r) = e {
            Some(r.clone())
        } else {
            None
        }
    })
}

fn step(name: &str) {
    eprintln!("RADICALE step ok: {name}");
}

fn ev_at(uid: &str, summary: &str, t: i64) -> String {
    ics(uid, summary, &fmt_utc(t))
}

#[test]
fn radicale_end_to_end() {
    let Ok(base) = std::env::var("RADICALE_URL") else {
        eprintln!("RADICALE_URL not set: skipping the Radicale test");
        return;
    };
    let base = if base.ends_with('/') {
        base
    } else {
        format!("{base}/")
    };
    let (raw, _) = session_as(USER_R, PASS_R, true);
    let now = now_unix();
    let day = 86400;

    // 1. a fresh calendar collection
    let name = format!(
        "cal{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let coll = format!("{base}{USER_R}/{name}/");
    let body = "<?xml version=\"1.0\"?><C:mkcalendar xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\"><D:set><D:prop>\
<D:displayname>Radicale test</D:displayname><C:supported-calendar-component-set><C:comp name=\"VEVENT\"/></C:supported-calendar-component-set>\
</D:prop></D:set></C:mkcalendar>";
    let r = raw
        .send(
            "MKCALENDAR",
            &coll,
            &[("Content-Type", "application/xml")],
            body.as_bytes().to_vec(),
        )
        .unwrap();
    assert_eq!(r.status, 201, "MKCALENDAR: {}", r.text());
    step("MKCALENDAR");
    let put = |path: &str, text: &str, hdr: &[(&str, &str)]| {
        raw.send(
            "PUT",
            &format!("{coll}{path}"),
            hdr,
            text.as_bytes().to_vec(),
        )
        .unwrap()
    };
    let get = |path: &str| {
        raw.send("GET", &format!("{coll}{path}"), &[], vec![])
            .unwrap()
    };
    let r = put(
        "s1.ics",
        &ev_at("s1", "Seeded", now + 3 * day),
        &[("If-None-Match", "*"), ("Content-Type", "text/calendar")],
    );
    assert!(r.is_success(), "seed PUT {}", r.status);

    // 2. discover by URL (http, allow_http)
    let t = tempfile::tempdir().unwrap();
    let (bdir, ldir) = (t.path().join("caldav"), t.path().join("local"));
    let real: TransportFactory = Arc::new(|allow| ureq_transport(allow).0);
    let opts = || Options {
        now: now_unix,
        ..Options::default()
    };
    let svc = CalDav::open_with(&bdir, &ldir, real.clone(), opts()).unwrap();
    svc.start_add_account(&base, USER_R, PASS_R, true);
    wait(&svc, |e| {
        matches!(e, ServiceEvent::AccountAdded(_)).then_some(())
    });
    let cals = svc.calendars();
    let mine = cals
        .iter()
        .find(|c| c.name == "Radicale test")
        .expect("calendar discovered");
    assert!(mine.writable);
    let id = mine.id.clone();
    step(&format!(
        "discovery by URL ({} calendars, writable)",
        cals.len()
    ));

    // 3. first sync
    let rep = sync(&svc);
    assert_eq!((rep.error.clone(), rep.added), (None, 1), "{rep:?}");
    assert_eq!(svc.events(&id).unwrap().events.len(), 1);
    let acc = &svc.accounts()[0];
    assert!(
        acc.calendars
            .iter()
            .find(|c| c.displayname == "Radicale test")
            .unwrap()
            .sync_token
            .is_some(),
        "Radicale offers sync-token"
    );
    step("first sync");
    assert!(!sync(&svc).touched());
    step("second sync is quiet");

    // 4. create / edit / delete from the service, verified on the server
    let ev = local_event("From rosie", "rosie-1");
    svc.create_event(&id, &ev).unwrap();
    let rep = sync(&svc);
    assert_eq!((rep.error.clone(), rep.pushed), (None, 1), "{rep:?}");
    let g = get("rosie-1.ics");
    assert_eq!(g.status, 200);
    assert!(g.text().contains("SUMMARY:From rosie"));
    step("create pushed");
    let mut ev2 = ev.clone();
    ev2.summary = "From rosie (edited)".into();
    svc.update_event(&id, &ev2).unwrap();
    let rep = sync(&svc);
    assert_eq!((rep.error.clone(), rep.pushed), (None, 1), "{rep:?}");
    assert!(get("rosie-1.ics")
        .text()
        .contains("SUMMARY:From rosie (edited)"));
    step("edit pushed");
    svc.delete_event(&id, "rosie-1").unwrap();
    let rep = sync(&svc);
    assert_eq!((rep.error.clone(), rep.pushed), (None, 1), "{rep:?}");
    assert_eq!(get("rosie-1.ics").status, 404);
    step("delete pushed");

    // 5. another client changes things; picked up incrementally
    put(
        "s2.ics",
        &ev_at("s2", "Other client", now + 4 * day),
        &[("If-None-Match", "*")],
    );
    let r = raw
        .send("DELETE", &format!("{coll}s1.ics"), &[], vec![])
        .unwrap();
    assert!(r.is_success());
    let rep = sync(&svc);
    assert_eq!(
        (rep.error.clone(), rep.added, rep.removed),
        (None, 1, 1),
        "{rep:?}"
    );
    let titles: Vec<String> = svc
        .events(&id)
        .unwrap()
        .events
        .iter()
        .map(|e| e.summary.clone())
        .collect();
    assert_eq!(titles, vec!["Other client"]);
    step("server-side add + delete picked up");

    // 6. 412 conflict -> server wins, note written
    let mut s2 = svc.events(&id).unwrap().events[0].clone();
    s2.summary = "Mine".into();
    svc.update_event(&id, &s2).unwrap();
    let etag = get("s2.ics").header("etag").unwrap().to_string();
    let r = put(
        "s2.ics",
        &ev_at("s2", "Theirs", now + 4 * day),
        &[("If-Match", &etag)],
    );
    assert!(r.is_success(), "other client PUT {}", r.status);
    let rep = sync(&svc);
    assert_eq!((rep.error.clone(), rep.conflicts), (None, 1), "{rep:?}");
    assert!(get("s2.ics").text().contains("SUMMARY:Theirs"));
    assert_eq!(svc.events(&id).unwrap().events[0].summary, "Theirs");
    let notes: Vec<String> = std::fs::read_dir(&ldir)
        .unwrap()
        .flatten()
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .collect();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("Conflict copy: Mine"));
    step("412 conflict -> note");

    // 7. offline queue: a closed port, then back
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let from = base
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();
    let (f2, to) = (from.clone(), format!("127.0.0.1:{port}"));
    let dead: TransportFactory = Arc::new(move |allow| {
        Arc::new(Rewrite {
            inner: ureq_transport(allow).0,
            from: f2.clone(),
            to: to.clone(),
        }) as Arc<dyn Transport>
    });
    drop(svc);
    let svc = CalDav::open_with(&bdir, &ldir, dead, opts()).unwrap();
    svc.create_event(&id, &local_event("Offline one", "off-1"))
        .unwrap();
    let rep = sync(&svc);
    assert_eq!(rep.error, Some(NetError::Connect), "{rep:?}");
    assert_eq!(
        svc.calendars().iter().find(|c| c.id == id).unwrap().pending,
        1
    );
    drop(svc);
    let svc = CalDav::open_with(&bdir, &ldir, real, opts()).unwrap();
    let rep = sync(&svc);
    assert_eq!((rep.error.clone(), rep.pushed), (None, 1), "{rep:?}");
    assert_eq!(get("off-1.ics").status, 200);
    step("offline queue replayed");

    // clean up the collection
    let _ = raw.send("DELETE", &coll, &[], vec![]);
}
