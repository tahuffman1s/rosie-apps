//! HTTP behind a small trait so tests can inject a fake server.
//!
//! HTTPS only (rustls + webpki roots through ureq 2, the same stack Rosie's
//! updater uses). Redirects are followed (up to 5) and ureq's `https_only`
//! is checked on every hop, so a redirect to plain `http://` fails with
//! `NetError::Insecure`. No headers are sent besides the user agent and `Range`.

use std::io::Read;
use std::time::Duration;

/// A response; `body` streams.
pub struct Response {
    pub status: u16,
    /// `Content-Length` of this body.
    pub len: Option<u64>,
    /// First byte offset from `Content-Range` (206 only).
    pub range_start: Option<u64>,
    pub body: Box<dyn Read + Send>,
}

pub trait Transport: Send + Sync {
    /// GET `url`; `from > 0` asks for `Range: bytes=<from>-`. Every HTTP status
    /// is an `Ok(Response)`; only transport failures are errors.
    fn get(&self, url: &str, from: u64) -> Result<Response, NetError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    /// DNS failure, connection refused, no route, network unreachable.
    Offline,
    Timeout,
    Http(u16),
    Tls(String),
    /// A non-https URL (or redirect) was refused.
    Insecure,
    Other(String),
}

impl NetError {
    /// A short sentence for the user.
    pub fn message(&self) -> String {
        match self {
            NetError::Offline => "No internet connection. Turn on Wi-Fi and try again.".into(),
            NetError::Timeout => "The server did not answer in time. Try again later.".into(),
            NetError::Http(404) | NetError::Http(410) => {
                "The file was not found on the server.".into()
            }
            NetError::Http(c) => format!("The server returned an error ({c})."),
            NetError::Tls(_) => "Could not make a secure connection.".into(),
            NetError::Insecure => "Refused to download over an insecure connection.".into(),
            NetError::Other(s) => format!("Download failed: {s}"),
        }
    }

    /// Classify an I/O error met while connecting or reading a body.
    pub fn from_io(e: &std::io::Error) -> NetError {
        use std::io::ErrorKind as K;
        match e.kind() {
            K::TimedOut | K::WouldBlock => return NetError::Timeout,
            K::ConnectionRefused | K::NotConnected | K::AddrNotAvailable => {
                return NetError::Offline
            }
            K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe | K::UnexpectedEof => {
                return NetError::Other("The connection was interrupted.".into())
            }
            _ => {}
        }
        if let Some(libc::ENETUNREACH) | Some(libc::EHOSTUNREACH) | Some(libc::ENETDOWN) =
            e.raw_os_error()
        {
            return NetError::Offline;
        }
        let text = e.to_string();
        if looks_like_tls(&text) {
            NetError::Tls(text)
        } else {
            NetError::Other(text)
        }
    }
}

fn looks_like_tls(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    [
        "certificate",
        "tls",
        "handshake",
        "rustls",
        "unknownissuer",
        "invalid peer",
        "notvalidforname",
    ]
    .iter()
    .any(|k| low.contains(k))
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

/// ureq 2 with rustls and webpki roots.
pub struct UreqTransport {
    agent: ureq::Agent,
    connect: Duration,
    read: Duration,
    allow_http: bool,
}

fn build_agent(connect: Duration, read: Duration, allow_http: bool) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent("rosie-dictionaries")
        .timeout_connect(connect)
        .timeout_read(read)
        .https_only(!allow_http)
        .redirects(5)
        .build()
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqTransport {
    /// Connect timeout 15 s, read timeout 60 s, https only.
    pub fn new() -> Self {
        Self::with_timeouts(Duration::from_secs(15), Duration::from_secs(60))
    }

    pub fn with_timeouts(connect: Duration, read: Duration) -> Self {
        UreqTransport {
            agent: build_agent(connect, read, false),
            connect,
            read,
            allow_http: false,
        }
    }

    /// Permit plain http (tests against a local server only).
    pub fn allow_http(mut self) -> Self {
        self.allow_http = true;
        self.agent = build_agent(self.connect, self.read, true);
        self
    }
}

/// "bytes 100-199/200" -> 100
fn content_range_start(v: &str) -> Option<u64> {
    let rest = v.trim().strip_prefix("bytes")?.trim_start();
    rest.split(['-', '/']).next()?.trim().parse().ok()
}

fn io_source(t: &ureq::Transport) -> Option<&std::io::Error> {
    std::error::Error::source(t).and_then(|s| s.downcast_ref::<std::io::Error>())
}

fn map_transport(t: ureq::Transport) -> NetError {
    use ureq::ErrorKind as K;
    match t.kind() {
        K::InsecureRequestHttpsOnly => NetError::Insecure,
        K::Dns => NetError::Offline,
        K::ConnectionFailed => match io_source(&t) {
            Some(e) if e.kind() == std::io::ErrorKind::TimedOut => NetError::Timeout,
            _ => NetError::Offline,
        },
        K::Io => match io_source(&t) {
            Some(e) => NetError::from_io(e),
            None => NetError::Other(t.to_string()),
        },
        _ => {
            let s = t.to_string();
            if looks_like_tls(&s) {
                NetError::Tls(s)
            } else {
                NetError::Other(s)
            }
        }
    }
}

fn to_response(resp: ureq::Response) -> Response {
    let status = resp.status();
    let len = resp
        .header("Content-Length")
        .and_then(|v| v.trim().parse().ok());
    let range_start = if status == 206 {
        resp.header("Content-Range").and_then(content_range_start)
    } else {
        None
    };
    Response {
        status,
        len,
        range_start,
        body: Box::new(resp.into_reader()),
    }
}

impl Transport for UreqTransport {
    fn get(&self, url: &str, from: u64) -> Result<Response, NetError> {
        if !self.allow_http
            && !url
                .get(..8)
                .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        {
            return Err(NetError::Insecure);
        }
        let mut req = self.agent.get(url);
        if from > 0 {
            req = req.set("Range", &format!("bytes={from}-"));
        }
        match req.call() {
            Ok(r) => Ok(to_response(r)),
            Err(ureq::Error::Status(_, r)) => Ok(to_response(r)),
            Err(ureq::Error::Transport(t)) => Err(map_transport(t)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_message() {
        assert_eq!(
            NetError::Offline.message(),
            "No internet connection. Turn on Wi-Fi and try again."
        );
    }

    #[test]
    fn messages_are_nonempty() {
        for e in [
            NetError::Timeout,
            NetError::Http(404),
            NetError::Http(503),
            NetError::Tls("x".into()),
            NetError::Insecure,
            NetError::Other("boom".into()),
        ] {
            assert!(!e.message().is_empty());
        }
        assert!(NetError::Http(503).message().contains("503"));
    }

    #[test]
    fn from_io_classifies() {
        use std::io::{Error, ErrorKind as K};
        assert_eq!(
            NetError::from_io(&Error::from(K::TimedOut)),
            NetError::Timeout
        );
        assert_eq!(
            NetError::from_io(&Error::from(K::ConnectionRefused)),
            NetError::Offline
        );
        assert_eq!(
            NetError::from_io(&Error::from_raw_os_error(libc::ENETUNREACH)),
            NetError::Offline
        );
        assert!(matches!(
            NetError::from_io(&Error::from(K::UnexpectedEof)),
            NetError::Other(_)
        ));
        assert!(matches!(
            NetError::from_io(&Error::new(
                K::InvalidData,
                "invalid peer certificate: UnknownIssuer"
            )),
            NetError::Tls(_)
        ));
        assert!(matches!(
            NetError::from_io(&Error::new(K::InvalidData, "bad")),
            NetError::Other(_)
        ));
    }

    #[test]
    fn content_range_parsing() {
        assert_eq!(content_range_start("bytes 100-199/200"), Some(100));
        assert_eq!(content_range_start("bytes 0-0/*"), Some(0));
        assert_eq!(content_range_start("items 1-2/3"), None);
        assert_eq!(content_range_start("bytes */200"), None);
    }

    #[test]
    fn plain_http_refused_by_default() {
        let t = UreqTransport::new();
        assert!(matches!(
            t.get("http://127.0.0.1:1/x", 0),
            Err(NetError::Insecure)
        ));
        assert!(matches!(
            t.get("ftp://example.org/x", 0),
            Err(NetError::Insecure)
        ));
    }
}
