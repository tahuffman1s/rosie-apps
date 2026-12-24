//! Tiny https servers with a self-signed certificate, and a client that trusts it.
#![allow(dead_code)]

use rosie_calendar::caldav::http::{HttpConfig, Secret, UreqTransport};
use rosie_calendar::caldav::session::Session;
use rustls_pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

pub struct Identity {
    pub cert: CertificateDer<'static>,
    pub server: Arc<rustls::ServerConfig>,
}

#[allow(deprecated)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Certificate valid for 127.0.0.1 and localhost.
pub fn identity() -> Identity {
    let ck =
        rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string(), "localhost".to_string()])
            .unwrap();
    let cert = CertificateDer::from_pem_slice(ck.cert.pem().as_bytes()).unwrap();
    let key = PrivateKeyDer::from_pem_slice(ck.signing_key.serialize_pem().as_bytes()).unwrap();
    let server = Arc::new(
        rustls::ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.clone()], key)
            .unwrap(),
    );
    Identity { cert, server }
}

pub struct TlsServer {
    pub port: u16,
    /// Request heads received (lower-cased header names are not guaranteed).
    pub heads: Arc<Mutex<Vec<String>>>,
}

impl TlsServer {
    pub fn got_auth(&self) -> bool {
        self.heads
            .lock()
            .unwrap()
            .iter()
            .any(|h| h.to_ascii_lowercase().contains("\r\nauthorization:"))
    }
    pub fn requests(&self) -> usize {
        self.heads.lock().unwrap().len()
    }
}

/// Serve every request with the text returned by `respond(request_head)`.
pub fn serve(id: &Identity, respond: impl Fn(&str) -> String + Send + 'static) -> TlsServer {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let heads = Arc::new(Mutex::new(vec![]));
    let (h2, cfg) = (heads.clone(), id.server.clone());
    std::thread::spawn(move || {
        while let Ok((tcp, _)) = l.accept() {
            let Ok(conn) = rustls::ServerConnection::new(cfg.clone()) else {
                continue;
            };
            let mut s = rustls::StreamOwned::new(conn, tcp);
            let mut head = Vec::new();
            let mut buf = [0u8; 2048];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => head.extend_from_slice(&buf[..n]),
                }
            }
            let head = String::from_utf8_lossy(&head).into_owned();
            let out = respond(&head);
            h2.lock().unwrap().push(head);
            let _ = s.write_all(out.as_bytes());
            let _ = s.flush();
            s.conn.send_close_notify();
            let _ = s.flush();
        }
    });
    TlsServer { port, heads }
}

pub fn redirect_to(location: &str) -> String {
    format!("HTTP/1.1 301 Moved\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}

pub const OK_EMPTY: &str = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// A session (https only) that trusts exactly this identity's certificate.
pub fn trusting_session(id: &Identity, user: &str, pass: &str) -> Session {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(id.cert.clone()).unwrap();
    let cfg = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let mut hc = HttpConfig::new(false);
    hc.tls_config = Some(Arc::new(cfg));
    hc.sleep = Arc::new(|_| {});
    Session::new(
        Arc::new(UreqTransport::new(hc)),
        user,
        Secret::new(pass),
        false,
    )
}
