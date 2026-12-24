//! localsend: LocalSend protocol v2 core (no UI).
//!
//! Pieces: [`model`] (wire JSON), [`identity`] (self-signed cert, fingerprint),
//! [`sanitize`] (file names, library routing), [`state`] (session/progress data for the UI),
//! [`server`] (HTTPS receiver), [`discovery`] (multicast), [`client`] (sender).

pub mod app;
pub mod client;
pub mod discovery;
mod http;
pub mod identity;
pub mod model;
pub mod sanitize;
pub mod server;
pub mod state;

use std::fmt;

/// Protocol default port (HTTP and multicast).
pub const DEFAULT_PORT: u16 = 53317;
/// Multicast group.
pub const MULTICAST_ADDR: std::net::Ipv4Addr = std::net::Ipv4Addr::new(224, 0, 0, 167);
/// Protocol version string we announce.
pub const PROTOCOL_VERSION: &str = "2.0";

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Tls(String),
    Json(String),
    /// Malformed HTTP.
    Http(String),
    /// The peer answered with an unexpected status.
    Status(u16),
    /// Receiver declined the transfer (403).
    Declined,
    /// PIN required or wrong (401).
    PinRequired,
    /// Receiver busy with another session (409).
    Busy,
    /// Peer certificate does not match the expected fingerprint.
    Fingerprint,
    Cancelled,
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "io: {e}"),
            Error::Tls(e) => write!(f, "tls: {e}"),
            Error::Json(e) => write!(f, "json: {e}"),
            Error::Http(e) => write!(f, "http: {e}"),
            Error::Status(s) => write!(f, "unexpected status {s}"),
            Error::Declined => write!(f, "declined by receiver"),
            Error::PinRequired => write!(f, "PIN required or wrong"),
            Error::Busy => write!(f, "receiver is busy"),
            Error::Fingerprint => write!(f, "certificate fingerprint mismatch"),
            Error::Cancelled => write!(f, "cancelled"),
            Error::Other(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<rustls::Error> for Error {
    fn from(e: rustls::Error) -> Self {
        Error::Tls(e.to_string())
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(H[(b >> 4) as usize] as char);
        s.push(H[(b & 15) as usize] as char);
    }
    s
}

/// Random lower-case hex string of `n` bytes (ids, tokens).
pub fn random_id(n: usize) -> String {
    use ring::rand::SecureRandom;
    let mut b = vec![0u8; n];
    ring::rand::SystemRandom::new()
        .fill(&mut b)
        .expect("system rng");
    hex(&b)
}

/// The ring crypto provider (the deprecation only concerns post-quantum key exchange, unavailable on ring).
#[allow(deprecated)]
pub(crate) fn provider() -> std::sync::Arc<rustls::crypto::CryptoProvider> {
    std::sync::Arc::new(rustls::crypto::ring::default_provider())
}
