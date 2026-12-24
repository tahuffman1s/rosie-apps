//! HTTP behind a small trait so tests can inject a fake server.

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
    /// GET `url`; `from > 0` asks for `Range: bytes=<from>-`.
    fn get(&self, url: &str, from: u64) -> Result<Response, NetError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    /// DNS failure, connection refused, no route, network unreachable.
    Offline,
    Timeout,
    Http(u16),
    Tls(String),
    Other(String),
}

impl NetError {
    pub fn message(&self) -> String {
        match self {
            NetError::Offline => "No internet connection.".into(),
            NetError::Timeout => "The server did not answer in time.".into(),
            NetError::Http(404) => "The file was not found on the server.".into(),
            NetError::Http(c) => format!("The server returned an error ({c})."),
            NetError::Tls(_) => "Could not make a secure connection.".into(),
            NetError::Other(s) => format!("Download failed: {s}"),
        }
    }

    /// Classify an I/O error met while reading a body or connecting.
    pub fn from_io(e: &std::io::Error) -> NetError {
        use std::io::ErrorKind as K;
        let text = e.to_string();
        let low = text.to_ascii_lowercase();
        if low.contains("certificate") || low.contains("tls") || low.contains("handshake") {
            return NetError::Tls(text);
        }
        match e.kind() {
            K::TimedOut | K::WouldBlock => NetError::Timeout,
            K::ConnectionRefused | K::NotConnected | K::AddrNotAvailable => NetError::Offline,
            K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe | K::UnexpectedEof => {
                NetError::Other("The connection was interrupted.".into())
            }
            _ => match e.raw_os_error() {
                Some(libc::ENETUNREACH) | Some(libc::EHOSTUNREACH) | Some(libc::ENETDOWN) => {
                    NetError::Offline
                }
                _ => NetError::Other(text),
            },
        }
    }
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

/// ureq 2 with rustls and webpki roots; same agent settings as Rosie's updater.
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl Default for UreqTransport {
    fn default() -> Self {
        UreqTransport {
            agent: ureq::AgentBuilder::new()
                .user_agent("rosie-fonts")
                .timeout_connect(Duration::from_secs(15))
                .timeout_read(Duration::from_secs(30))
                .build(),
        }
    }
}

impl UreqTransport {
    pub fn new() -> Self {
        Self::default()
    }
}

/// "bytes 100-199/200" -> 100
fn content_range_start(v: &str) -> Option<u64> {
    let rest = v.trim().strip_prefix("bytes")?.trim_start();
    rest.split(['-', '/']).next()?.trim().parse().ok()
}

fn map_ureq(e: ureq::Error) -> NetError {
    match e {
        ureq::Error::Status(code, _) => NetError::Http(code),
        ureq::Error::Transport(t) => {
            use ureq::ErrorKind as K;
            match t.kind() {
                K::Dns | K::ConnectionFailed => NetError::Offline,
                K::Io => {
                    let io = std::error::Error::source(&t)
                        .and_then(|s| s.downcast_ref::<std::io::Error>())
                        .map(NetError::from_io);
                    io.unwrap_or_else(|| NetError::Other(t.to_string()))
                }
                _ => {
                    let s = t.to_string();
                    let low = s.to_ascii_lowercase();
                    if low.contains("certificate") || low.contains("tls") {
                        NetError::Tls(s)
                    } else {
                        NetError::Other(s)
                    }
                }
            }
        }
    }
}

impl Transport for UreqTransport {
    fn get(&self, url: &str, from: u64) -> Result<Response, NetError> {
        let mut req = self.agent.get(url);
        if from > 0 {
            req = req.set("Range", &format!("bytes={from}-"));
        }
        let resp = req.call().map_err(map_ureq)?;
        let status = resp.status();
        let len = resp
            .header("Content-Length")
            .and_then(|v| v.trim().parse().ok());
        let range_start = resp.header("Content-Range").and_then(content_range_start);
        Ok(Response {
            status,
            len,
            range_start,
            body: Box::new(resp.into_reader()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_header() {
        assert_eq!(content_range_start("bytes 100-199/200"), Some(100));
        assert_eq!(content_range_start("bytes */200"), None);
    }

    #[test]
    fn messages() {
        assert_eq!(NetError::Offline.message(), "No internet connection.");
        assert!(NetError::Http(500).message().contains("500"));
    }
}
