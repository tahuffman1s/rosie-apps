//! Redirect handling over https: credentials follow a redirect only within the same
//! registrable domain; downgrades to http are refused.
mod support;
use rosie_calendar::caldav::http::NetError;
use support::tls::*;
use support::*;

fn propfind(
    s: &rosie_calendar::caldav::session::Session,
    url: &str,
) -> Result<rosie_calendar::caldav::http::Resp, NetError> {
    s.propfind(url, 0, "<x/>")
}

#[test]
fn credentials_follow_a_redirect_to_the_same_host() {
    let id = identity();
    let b = serve(&id, |_| OK_EMPTY.to_string());
    let bport = b.port;
    let a = serve(&id, move |_| {
        redirect_to(&format!("https://127.0.0.1:{bport}/dav/"))
    });
    let s = trusting_session(&id, USER, PASS);
    let r = propfind(
        &s,
        &format!("https://127.0.0.1:{}/.well-known/caldav", a.port),
    )
    .unwrap();
    assert_eq!(r.status, 200);
    assert!(
        a.got_auth() && b.got_auth(),
        "same host: credentials are kept"
    );
}

#[test]
fn credentials_are_dropped_for_an_unrelated_host() {
    let id = identity();
    let b = serve(&id, |_| OK_EMPTY.to_string());
    let bport = b.port;
    // localhost vs 127.0.0.1: different hosts, no shared registrable domain
    let a = serve(&id, move |_| {
        redirect_to(&format!("https://localhost:{bport}/dav/"))
    });
    let s = trusting_session(&id, USER, PASS);
    let r = propfind(&s, &format!("https://127.0.0.1:{}/", a.port)).unwrap();
    assert_eq!(r.status, 200);
    assert!(a.got_auth());
    assert_eq!(b.requests(), 1);
    assert!(!b.got_auth(), "credentials leaked to an unrelated host");
}

#[test]
fn https_to_http_redirect_is_refused() {
    let id = identity();
    let plain = Fake::start();
    let target = plain.url("/dav/");
    let a = serve(&id, move |_| redirect_to(&target));
    let s = trusting_session(&id, USER, PASS);
    let e = propfind(&s, &format!("https://127.0.0.1:{}/", a.port)).unwrap_err();
    assert!(
        matches!(e, NetError::Protocol(ref m) if m.contains("https to http")),
        "{e:?}"
    );
    assert!(
        plain.log().is_empty(),
        "nothing may be sent to the http target"
    );
}
