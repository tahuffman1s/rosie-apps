//! Discovery against the fake server.
mod support;
use rosie_calendar::caldav::discovery::{discover, test_connection, DiscoverOptions};
use rosie_calendar::caldav::http::NetError;
use support::*;

fn opts() -> DiscoverOptions {
    DiscoverOptions::default()
}

#[test]
fn by_server_root_url_follows_principal_and_home_set() {
    let f = Fake::start();
    let (s, _) = session();
    let (acc, cals) = discover(&s, &f.url("/"), &opts()).unwrap();
    assert_eq!(acc.username, "alice");
    assert!(acc.principal_url.ends_with(PRINCIPAL));
    assert!(acc.home_url.ends_with(HOME));
    assert!(acc.allow_http);
    // inbox (not a calendar) is skipped; both calendars listed with their properties
    let names: Vec<&str> = cals.iter().map(|c| c.displayname.as_str()).collect();
    assert_eq!(names, vec!["Personal & Co", "Work"]);
    let personal = &cals[0];
    assert_eq!(personal.href, CAL);
    assert_eq!(personal.color.as_deref(), Some("#112233FF"));
    assert!(personal.writable && personal.supports_sync_token());
    assert!(personal.ctag.is_some());
    assert!(!cals[1].writable, "work has only the read privilege");
    assert!(!cals[1].supports_sync_token());
    assert_eq!(acc.calendars.len(), 2);
}

#[test]
fn by_well_known_url() {
    let f = Fake::start();
    let (s, _) = session();
    let (acc, cals) = discover(&s, &f.url("/.well-known/caldav"), &opts()).unwrap();
    assert_eq!(cals.len(), 2);
    assert!(acc.home_url.ends_with(HOME));
}

#[test]
fn wrong_path_falls_back_to_well_known() {
    let f = Fake::start();
    let (s, _) = session();
    let cals = test_connection(&s, &f.url("/nope/"), &opts()).unwrap();
    assert_eq!(cals.len(), 2);
    let log = f.log();
    assert_eq!(log[0].path, "/nope/");
    assert!(log.iter().any(|l| l.path == "/.well-known/caldav"));
}

#[test]
fn by_email_domain_with_hook() {
    let f = Fake::start();
    let (s, _) = session();
    let mut o = opts();
    o.domain_overrides
        .insert("example.test".into(), f.url("/.well-known/caldav"));
    let (acc, cals) = discover(&s, "alice@Example.test", &o).unwrap();
    assert_eq!(cals.len(), 2);
    assert_eq!(acc.label, "alice@Example.test");
}

#[test]
fn url_pointing_at_a_calendar_or_the_home_set() {
    let f = Fake::start();
    let (s, _) = session();
    let (acc, cals) = discover(&s, &f.url(CAL), &opts()).unwrap();
    assert_eq!(cals.len(), 1);
    assert_eq!(cals[0].href, CAL);
    assert!(acc.home_url.ends_with(HOME));
    let (_, cals) = discover(&s, &f.url(HOME), &opts()).unwrap();
    assert_eq!(cals.len(), 2);
}

#[test]
fn google_is_refused_without_network() {
    let f = Fake::start();
    let (s, _) = session();
    let e = discover(&s, "someone@gmail.com", &opts()).unwrap_err();
    assert_eq!(e, NetError::GoogleUnsupported);
    assert_eq!(
        e.message(),
        "Google Calendar needs OAuth sign-in, which this app does not support."
    );
    assert_eq!(
        discover(&s, "https://www.google.com/calendar/dav/x/", &opts()).unwrap_err(),
        NetError::GoogleUnsupported
    );
    assert!(f.log().is_empty());
}

#[test]
fn wrong_password_is_auth() {
    let f = Fake::start();
    let (s, _) = session_as("alice", "wrong", true);
    assert_eq!(
        discover(&s, &f.url("/"), &opts()).unwrap_err(),
        NetError::Auth
    );
    assert_eq!(NetError::Auth.message(), "Wrong user name or password.");
}

#[test]
fn wrong_path_without_well_known_is_not_found() {
    let f = Fake::start();
    f.set_wellknown(false);
    let (s, _) = session();
    assert_eq!(
        discover(&s, &f.url("/nope/"), &opts()).unwrap_err(),
        NetError::NotFound
    );
}

#[test]
fn plain_web_server_is_not_caldav() {
    let f = Fake::start();
    f.set_plain_web(true);
    let (s, _) = session();
    assert_eq!(
        discover(&s, &f.url("/"), &opts()).unwrap_err(),
        NetError::NotCalDav
    );
}

#[test]
fn http_is_refused_unless_allowed() {
    let f = Fake::start();
    let (s, _) = session_as(USER, PASS, false);
    assert_eq!(
        discover(&s, &f.url("/"), &opts()).unwrap_err(),
        NetError::InsecureNotAllowed
    );
    assert!(f.log().is_empty(), "nothing may be sent over plain http");
    // a bare host name defaults to https, which the fake does not speak: still no http request
    let (s, _) = session();
    assert!(discover(&s, &f.url("/"), &opts()).is_ok());
}

#[test]
fn credentials_in_the_url_are_stripped() {
    let f = Fake::start();
    let (s, _) = session();
    let input = format!("http://alice:secret@{}/", f.addr);
    let (acc, _) = discover(&s, &input, &opts()).unwrap();
    assert!(!acc.server_url.contains("secret") && !acc.server_url.contains('@'));
    assert!(!format!("{acc:?}").contains("secret"));
    for l in f.log() {
        assert!(!l.path.contains("secret"));
        assert!(l.has_auth, "auth goes in the header");
    }
}

#[test]
fn auth_is_not_forwarded_to_another_origin() {
    let a = Fake::start();
    let b = Fake::start();
    a.redirect_wellknown_to(&b.url(PRINCIPAL));
    let (s, _) = session();
    // A redirects to B; the transport must not send Authorization to B, so B answers 401.
    let e = discover(&s, &a.url("/.well-known/caldav"), &opts()).unwrap_err();
    assert_eq!(e, NetError::Auth);
    assert!(!b.log().is_empty());
    assert!(
        b.log().iter().all(|l| !l.has_auth),
        "credentials leaked to another origin"
    );
}
