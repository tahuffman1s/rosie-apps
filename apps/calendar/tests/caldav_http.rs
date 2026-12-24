//! Transport behaviour: retries, backoff, redirects, timeouts, error classes, secrecy.
mod support;
use rosie_calendar::caldav::http::*;
use rosie_calendar::caldav::session::Session;
use std::time::Duration;
use support::*;

fn secs(s: &Sleeps) -> Vec<u64> {
    s.lock().unwrap().iter().map(|d| d.as_secs()).collect()
}

fn propfind_cal(s: &Session, f: &Fake) -> Result<Resp, NetError> {
    s.propfind(
        &f.cal_url(),
        0,
        "<D:propfind xmlns:D=\"DAV:\"><D:prop><D:resourcetype/></D:prop></D:propfind>",
    )
}

#[test]
fn custom_methods_work_and_credentials_are_sent_in_a_header() {
    let f = Fake::start();
    let (s, _) = session();
    let r = propfind_cal(&s, &f).unwrap();
    assert_eq!(r.status, 207);
    assert!(r.header("dav").is_some());
    let l = &f.log()[0];
    assert_eq!(l.method, "PROPFIND");
    assert_eq!(l.depth.as_deref(), Some("0"));
    assert!(l.has_auth);
}

#[test]
fn retry_after_is_honoured_once() {
    let f = Fake::start();
    f.fail_next("PROPFIND", Failure::Status(503, Some(2)));
    let (s, sleeps) = session();
    assert_eq!(propfind_cal(&s, &f).unwrap().status, 207);
    assert_eq!(secs(&sleeps), vec![2]);
    assert_eq!(f.count("PROPFIND"), 2);
}

#[test]
fn retry_after_is_capped_at_60_seconds() {
    let f = Fake::start();
    f.fail_next("PROPFIND", Failure::Status(429, Some(3600)));
    let (s, sleeps) = session();
    assert_eq!(propfind_cal(&s, &f).unwrap().status, 207);
    assert_eq!(secs(&sleeps), vec![60]);
}

#[test]
fn exponential_backoff_1_2_4_then_gives_up() {
    let f = Fake::start();
    for _ in 0..4 {
        f.fail_next("PROPFIND", Failure::Status(503, None));
    }
    let (s, sleeps) = session();
    let r = propfind_cal(&s, &f).unwrap();
    assert_eq!(r.status, 503);
    assert_eq!(secs(&sleeps), vec![1, 2, 4]);
    assert_eq!(f.count("PROPFIND"), 4);
}

#[test]
fn closed_connection_is_retried() {
    let f = Fake::start();
    f.fail_next("PROPFIND", Failure::Close);
    let (s, sleeps) = session();
    assert_eq!(propfind_cal(&s, &f).unwrap().status, 207);
    assert_eq!(secs(&sleeps), vec![1]);
}

#[test]
fn client_errors_are_not_retried() {
    let f = Fake::start();
    let (s, sleeps) = session();
    let r = s.send("GET", &f.url("/nothing"), &[], vec![]).unwrap();
    assert_eq!(r.status, 404);
    assert!(sleeps.lock().unwrap().is_empty());
    assert_eq!(status_error(404), NetError::NotFound);
    assert_eq!(status_error(403), NetError::Forbidden);
    assert_eq!(status_error(500), NetError::Http(500));
}

#[test]
fn stalled_server_times_out() {
    let f = Fake::start();
    f.fail_next("PROPFIND", Failure::Stall(1500));
    let sleeps: Sleeps = Default::default();
    let mut cfg = HttpConfig::new(true);
    cfg.io_timeout = Duration::from_millis(300);
    cfg.max_retries = 0;
    let s2 = sleeps.clone();
    cfg.sleep = std::sync::Arc::new(move |d| s2.lock().unwrap().push(d));
    let s = Session::new(
        std::sync::Arc::new(UreqTransport::new(cfg)),
        USER,
        Secret::new(PASS),
        true,
    );
    assert_eq!(propfind_cal(&s, &f).unwrap_err(), NetError::Timeout);
}

#[test]
fn refused_connection_is_connect_error() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    let (s, _) = session();
    let e = s
        .send("GET", &format!("http://127.0.0.1:{port}/"), &[], vec![])
        .unwrap_err();
    assert_eq!(e, NetError::Connect);
}

#[test]
fn redirect_loop_stops_after_five_hops() {
    let f = Fake::start();
    f.redirect_wellknown_to(&f.url("/.well-known/caldav"));
    let (s, _) = session();
    let e = s
        .send("GET", &f.url("/.well-known/caldav"), &[], vec![])
        .unwrap_err();
    assert!(
        matches!(e, NetError::Protocol(ref m) if m.contains("redirect")),
        "{e:?}"
    );
    assert_eq!(f.count("GET"), 6);
}

#[test]
fn put_is_not_redirected() {
    let f = Fake::start();
    let (s, _) = session();
    // a 301 to a PUT would be returned as is, not followed
    let r = s
        .send("PUT", &f.url("/.well-known/caldav"), &[], b"x".to_vec())
        .unwrap();
    assert_eq!(r.status, 301);
}

#[test]
fn clock_hint_for_tls_errors() {
    let e = NetError::Tls {
        detail: "certificate not yet valid".into(),
    };
    assert!(e.message_at(0).contains("clock"));
    assert!(!e.message_at(1_800_000_000).contains("clock"));
}

#[test]
fn every_error_has_a_short_message() {
    let all = [
        NetError::Offline,
        NetError::Connect,
        NetError::Tls {
            detail: "certificate expired".into(),
        },
        NetError::Timeout,
        NetError::Auth,
        NetError::Forbidden,
        NetError::NotFound,
        NetError::NotCalDav,
        NetError::Http(502),
        NetError::Protocol("bad XML".into()),
        NetError::InsecureNotAllowed,
        NetError::GoogleUnsupported,
        NetError::BadInput("Enter your user name.".into()),
    ];
    for e in all {
        let m = e.message();
        assert!(!m.is_empty() && m.len() < 90 && !m.contains('\n'), "{m}");
    }
}

#[test]
fn passwords_never_appear_in_debug_output() {
    let pw = "hunter2-very-secret";
    let secret = Secret::new(pw);
    let creds = Credentials {
        user: "alice".into(),
        pass: secret.clone(),
    };
    let req = Req {
        method: "PROPFIND".into(),
        url: "http://127.0.0.1:1/x".into(),
        headers: vec![("Depth".into(), "0".into())],
        body: vec![],
        auth: Some(creds.clone()),
    };
    let (t, _) = ureq_transport(true);
    let sess = Session::new(t, "alice", secret.clone(), true);
    let errors = [
        NetError::Offline,
        NetError::Connect,
        NetError::Tls { detail: "x".into() },
        NetError::Timeout,
        NetError::Auth,
        NetError::Forbidden,
        NetError::NotFound,
        NetError::NotCalDav,
        NetError::Http(500),
        NetError::Protocol("p".into()),
        NetError::InsecureNotAllowed,
        NetError::GoogleUnsupported,
    ];
    let mut all = vec![
        format!("{secret:?} {secret}"),
        format!("{creds:?}"),
        format!("{req:?}"),
        format!("{req:#?}"),
        format!("{sess:?}"),
    ];
    for e in &errors {
        all.push(format!("{e:?} {e}"));
    }
    // a failed real request must not echo credentials either
    let f = Fake::start();
    let (s2, _) = session_as("alice", pw, true);
    let err = propfind_cal(&s2, &f).unwrap_err();
    all.push(format!("{err:?}"));
    for text in all {
        assert!(!text.contains(pw), "password leaked in: {text}");
    }
    assert_eq!(format!("{secret}"), "***");
}
