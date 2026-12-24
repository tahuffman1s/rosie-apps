//! A server with a self-signed certificate must be classified as a TLS failure
//! (and no credentials may be sent to it).
mod support;
use rosie_calendar::caldav::http::NetError;
use rustls_pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use support::*;

#[test]
fn self_signed_certificate_is_a_tls_error() {
    let ck = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).unwrap();
    let cert = CertificateDer::from_pem_slice(ck.cert.pem().as_bytes()).unwrap();
    let key = PrivateKeyDer::from_pem_slice(ck.signing_key.serialize_pem().as_bytes()).unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = Arc::new(
        rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap(),
    );
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let received = Arc::new(Mutex::new(Vec::<u8>::new()));
    let rec = received.clone();
    std::thread::spawn(move || {
        while let Ok((tcp, _)) = l.accept() {
            let conn = rustls::ServerConnection::new(cfg.clone()).unwrap();
            let mut s = rustls::StreamOwned::new(conn, tcp);
            let mut buf = [0u8; 4096];
            if let Ok(n) = s.read(&mut buf) {
                rec.lock().unwrap().extend_from_slice(&buf[..n]);
            }
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let (s, sleeps) = session_as(USER, PASS, false);
    let e = s
        .propfind(&format!("https://127.0.0.1:{port}/"), 0, "<x/>")
        .unwrap_err();
    match &e {
        NetError::Tls { detail } => assert!(detail.contains("certificate"), "{detail}"),
        other => panic!("expected Tls, got {other:?}"),
    }
    assert!(
        received.lock().unwrap().is_empty(),
        "no request (and no password) may reach an untrusted server"
    );
    assert!(e.message().starts_with("Secure connection failed"));
    assert!(e.message_at(1000).contains("clock is not set"));
    assert!(
        sleeps.lock().unwrap().is_empty(),
        "TLS failures are not retried"
    );
}
