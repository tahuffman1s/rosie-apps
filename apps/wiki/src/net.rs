//! HTTP(S) behind a small trait, so tests and the demo scenes run on a made-up server.

use std::io::Read;
use std::time::Duration;

/// Largest catalogue document read (bytes, after decompression).
pub const MAX_FEED: usize = 12 << 20;
/// Before this (2024-01-01) the clock is taken as not set: certificates cannot be checked.
const CLOCK_SET_AFTER: u64 = 1_704_067_200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    /// No route, DNS failure or refused connection.
    Offline,
    ClockNotSet,
    Timeout,
    Http(u16),
    TooLarge,
    Tls(String),
    /// The answer is not the list that was asked for.
    NotCatalog,
    /// The file arrived damaged (its checksum or its size is wrong).
    Damaged,
    /// Not enough room: (needed, free).
    NoSpace(u64, u64),
    Cancelled,
    Disk(String),
    Other(String),
}

impl NetError {
    /// A short text for the user.
    pub fn message(&self) -> String {
        match self {
            NetError::Offline => "Could not reach Kiwix. Check the Wi-Fi connection.".into(),
            NetError::ClockNotSet => "The device clock is not set, so secure connections fail. Set the date and time in Rosie\u{2019}s settings.".into(),
            NetError::Timeout => "The server did not answer in time. What has arrived is kept: try again to go on.".into(),
            NetError::Http(404 | 410) => "The file is no longer on the server. Open the list again: there may be a newer one.".into(),
            NetError::Http(s) if *s >= 500 => format!("The server is having trouble (error {s}). Try again later."),
            NetError::Http(s) => format!("The server refused the request (error {s})."),
            NetError::TooLarge => "The server sent more data than this app reads.".into(),
            NetError::Tls(_) => "The secure connection failed. Check the date and time in Rosie\u{2019}s settings.".into(),
            NetError::NotCatalog => "Kiwix did not send its list. Try again later.".into(),
            NetError::Damaged => "The file arrived damaged and was deleted. Download it again.".into(),
            NetError::NoSpace(need, free) => format!("Not enough room: {} more are needed, {} are free.", crate::store::size_text(*need), crate::store::size_text(*free)),
            NetError::Cancelled => "The download was stopped. What has arrived is kept.".into(),
            NetError::Disk(_) => "The file could not be written. The storage may be full.".into(),
            NetError::Other(_) => "The connection was interrupted. What has arrived is kept: try again to go on.".into(),
        }
    }
}

/// An answer whose body streams.
pub struct Response {
    pub status: u16,
    /// `Content-Length` of this body.
    pub len: Option<u64>,
    /// First byte offset from `Content-Range` (206 only).
    pub range_start: Option<u64>,
    pub body: Box<dyn Read + Send>,
}

pub trait Transport: Send + Sync {
    /// A whole document of at most `max` bytes.
    fn get(&self, url: &str, max: usize) -> Result<Vec<u8>, NetError>;
    /// Start a download; `from > 0` asks for the bytes from there on (`Range`).
    fn open(&self, url: &str, from: u64) -> Result<Response, NetError>;
    /// Wait a moment before asking again after a connection broke (the tests do not wait).
    fn pause(&self) {
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
}

fn system_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The real transport: ureq with rustls.
pub struct UreqTransport {
    agent: ureq::Agent,
    /// No overall timeout: a gigabyte over the reader's Wi-Fi takes as long as it takes.
    slow: ureq::Agent,
}

const UA: &str = concat!(
    "rosie-wiki/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/tahuffman1s/rosie-apps)"
);

impl Default for UreqTransport {
    fn default() -> Self {
        let base = || {
            ureq::AgentBuilder::new()
                .user_agent(UA)
                .timeout_connect(Duration::from_secs(15))
                .timeout_read(Duration::from_secs(45))
                .redirects(8)
        };
        UreqTransport {
            agent: base().timeout(Duration::from_secs(90)).build(),
            slow: base().build(),
        }
    }
}

pub fn classify_text(text: &str) -> NetError {
    let l = text.to_ascii_lowercase();
    if ["certificate", "tls", "handshake", "notvalidyet", "expired"]
        .iter()
        .any(|k| l.contains(k))
    {
        NetError::Tls(text.to_string())
    } else if l.contains("timed out") || l.contains("timeout") || l.contains("would block") {
        NetError::Timeout
    } else if ["dns", "resolve", "unreachable", "refused", "no route"]
        .iter()
        .any(|k| l.contains(k))
    {
        NetError::Offline
    } else {
        NetError::Other(text.to_string())
    }
}

fn map(e: ureq::Error) -> NetError {
    match e {
        ureq::Error::Status(code, _) => NetError::Http(code),
        ureq::Error::Transport(t) => match t.kind() {
            ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed => NetError::Offline,
            _ => classify_text(&t.to_string()),
        },
    }
}

/// "bytes 100-199/200" -> 100
fn content_range_start(v: &str) -> Option<u64> {
    let rest = v.trim().strip_prefix("bytes")?.trim_start();
    rest.split(['-', '/']).next()?.trim().parse().ok()
}

impl UreqTransport {
    fn check_clock(url: &str) -> Result<(), NetError> {
        if url.starts_with("https://") && system_unix() < CLOCK_SET_AFTER {
            return Err(NetError::ClockNotSet);
        }
        Ok(())
    }
}

impl Transport for UreqTransport {
    fn get(&self, url: &str, max: usize) -> Result<Vec<u8>, NetError> {
        Self::check_clock(url)?;
        let resp = self.agent.get(url).call().map_err(map)?;
        let mut body = Vec::new();
        resp.into_reader()
            .take(max as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|e| classify_text(&e.to_string()))?;
        if body.len() > max {
            return Err(NetError::TooLarge);
        }
        Ok(body)
    }

    fn open(&self, url: &str, from: u64) -> Result<Response, NetError> {
        Self::check_clock(url)?;
        // No compression: the file is compressed already, and a range must be of its bytes.
        let mut req = self.slow.get(url).set("Accept-Encoding", "identity");
        if from > 0 {
            req = req.set("Range", &format!("bytes={from}-"));
        }
        let resp = match req.call() {
            Ok(r) => r,
            // "Range not satisfiable" is an answer the caller deals with.
            Err(ureq::Error::Status(416, _)) => {
                return Ok(Response {
                    status: 416,
                    len: None,
                    range_start: None,
                    body: Box::new(std::io::empty()),
                })
            }
            Err(e) => return Err(map(e)),
        };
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
    fn errors_are_told_apart_and_have_messages() {
        assert_eq!(
            classify_text("invalid peer certificate: Expired"),
            NetError::Tls("invalid peer certificate: Expired".into())
        );
        assert_eq!(classify_text("read timed out"), NetError::Timeout);
        assert_eq!(classify_text("Network is unreachable"), NetError::Offline);
        for e in [
            NetError::Offline,
            NetError::ClockNotSet,
            NetError::Timeout,
            NetError::Http(404),
            NetError::Http(503),
            NetError::Http(403),
            NetError::TooLarge,
            NetError::Tls("x".into()),
            NetError::NotCatalog,
            NetError::Damaged,
            NetError::NoSpace(5 << 20, 1 << 20),
            NetError::Cancelled,
            NetError::Disk("x".into()),
            NetError::Other("x".into()),
        ] {
            assert!(e.message().ends_with('.'), "{e:?}");
        }
        assert_eq!(
            NetError::NoSpace(5 << 20, 1 << 20).message(),
            "Not enough room: 5.0 MB more are needed, 1.0 MB are free."
        );
    }
}
