//! HTTPS transport. Everything goes through [`Transport`], so tests and the demo scenes run
//! on recorded files.

use std::io::Read;
use std::time::Duration;

use crate::date::clock_is_set;

/// Largest feed document read (bytes, after decompression).
pub const MAX_FEED: usize = 4 << 20;
/// Largest web page read when looking for feeds or for the article text.
pub const MAX_PAGE: usize = 2 << 20;

/// Why a request failed before there was a usable body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    /// No route, DNS failure or refused connection.
    Offline,
    /// The device clock is not set, so certificates cannot be checked.
    ClockNotSet,
    Timeout,
    /// The server answered with an error status.
    Http(u16),
    TooLarge,
    Tls(String),
    Other(String),
}

impl NetError {
    /// A short text for the user.
    pub fn message(&self) -> String {
        match self {
            NetError::Offline => "Could not reach the site. Check the address and the Wi-Fi connection.".into(),
            NetError::ClockNotSet => "The device clock is not set, so secure connections fail. Set the date and time in Rosie\u{2019}s settings.".into(),
            NetError::Timeout => "The site did not answer in time.".into(),
            NetError::Http(404 | 410) => "The site has no page at that address (error 404).".into(),
            NetError::Http(401 | 403) => "The site refused the request (not allowed).".into(),
            NetError::Http(429) => "The site refused the request (too many requests). Try again later.".into(),
            NetError::Http(s) if *s >= 500 => format!("The site is having trouble (error {s}). Try again later."),
            NetError::Http(s) => format!("The site refused the request (error {s})."),
            NetError::TooLarge => "The site sent more data than this app reads.".into(),
            NetError::Tls(t) if is_cert_date_text(&t.to_ascii_lowercase()) => {
                "The secure connection failed: the site\u{2019}s certificate does not match the device\u{2019}s date. Check the date and time in Rosie\u{2019}s settings.".into()
            }
            NetError::Tls(_) => "The secure connection to the site failed.".into(),
            NetError::Other(_) => "The request failed.".into(),
        }
    }
}

/// A GET request. `etag` and `last_modified` make it conditional: an unchanged document
/// comes back as [`Fetched::NotModified`] without a body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub max_bytes: usize,
}

impl Request {
    pub fn new(url: &str, max_bytes: usize) -> Request {
        Request {
            url: url.to_string(),
            etag: None,
            last_modified: None,
            max_bytes,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    /// The URL the body came from, after redirects.
    pub url: String,
    pub content_type: String,
    pub body: Vec<u8>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl Response {
    /// The body as text (see [`crate::text::decode`]).
    pub fn text(&self) -> String {
        crate::text::decode(&self.body, &self.content_type)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fetched {
    Body(Response),
    NotModified,
}

pub trait Transport: Send + Sync {
    fn get(&self, req: &Request) -> Result<Fetched, NetError>;
}

/// Fetch a URL's body without conditions.
pub fn get(t: &dyn Transport, url: &str, max_bytes: usize) -> Result<Response, NetError> {
    match t.get(&Request::new(url, max_bytes))? {
        Fetched::Body(r) => Ok(r),
        Fetched::NotModified => Err(NetError::Other("unexpected 304".into())),
    }
}

/// The device's unix time now (0 if the system clock is before 1970).
pub fn system_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The real transport: ureq with rustls.
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

/// What the app asks for: feeds first, pages second.
const ACCEPT: &str = "application/atom+xml, application/rss+xml, application/feed+json, application/xml;q=0.9, text/xml;q=0.9, application/json;q=0.8, text/html;q=0.7, */*;q=0.5";

impl UreqTransport {
    /// An agent with 10 s connect, 20 s read and 45 s overall timeouts, at most 5 redirects.
    pub fn new() -> UreqTransport {
        let agent = ureq::AgentBuilder::new()
            .user_agent(concat!(
                "rosie-feeds/",
                env!("CARGO_PKG_VERSION"),
                " (+https://github.com/tahuffman1s/rosie-apps)"
            ))
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(20))
            .timeout(Duration::from_secs(45))
            .redirects(5)
            .build();
        UreqTransport { agent }
    }
}

/// Read at most `max` bytes; None when there is more.
fn read_bounded(r: impl Read, max: usize) -> Result<Option<Vec<u8>>, NetError> {
    let mut v = Vec::new();
    r.take(max as u64 + 1)
        .read_to_end(&mut v)
        .map_err(|e| classify_text(&e.to_string(), system_unix()))?;
    Ok((v.len() <= max).then_some(v))
}

fn is_tls_text(lower: &str) -> bool {
    [
        "certificate",
        "tls",
        "handshake",
        "notvalidyet",
        "expired",
        "not valid",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

/// Whether error text looks like a certificate-date problem (what a wrong clock causes).
fn is_cert_date_text(lower: &str) -> bool {
    ["notvalidyet", "expired", "not valid"]
        .iter()
        .any(|k| lower.contains(k))
}

fn classify_text(text: &str, unix: i64) -> NetError {
    let lower = text.to_ascii_lowercase();
    if is_tls_text(&lower) {
        if is_cert_date_text(&lower) && !clock_is_set(unix) {
            return NetError::ClockNotSet;
        }
        return NetError::Tls(text.to_string());
    }
    if lower.contains("timed out") || lower.contains("timeout") || lower.contains("would block") {
        return NetError::Timeout;
    }
    NetError::Other(text.to_string())
}

fn classify_transport(kind: ureq::ErrorKind, text: &str, unix: i64) -> NetError {
    match classify_text(text, unix) {
        NetError::Other(_)
            if matches!(
                kind,
                ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed
            ) =>
        {
            NetError::Offline
        }
        NetError::Other(_) if matches!(kind, ureq::ErrorKind::TooManyRedirects) => {
            NetError::Other("too many redirects".into())
        }
        e => e,
    }
}

impl Transport for UreqTransport {
    fn get(&self, req: &Request) -> Result<Fetched, NetError> {
        if !clock_is_set(system_unix()) && req.url.starts_with("https://") {
            return Err(NetError::ClockNotSet);
        }
        let mut r = self.agent.get(&req.url).set("Accept", ACCEPT);
        if let Some(e) = &req.etag {
            r = r.set("If-None-Match", e);
        }
        if let Some(m) = &req.last_modified {
            r = r.set("If-Modified-Since", m);
        }
        let resp = match r.call() {
            Ok(resp) => resp,
            Err(ureq::Error::Status(status, _)) => return Err(NetError::Http(status)),
            Err(ureq::Error::Transport(t)) => {
                return Err(classify_transport(t.kind(), &t.to_string(), system_unix()))
            }
        };
        if resp.status() == 304 {
            return Ok(Fetched::NotModified);
        }
        if !(200..300).contains(&resp.status()) {
            return Err(NetError::Http(resp.status()));
        }
        let header = |n: &str| {
            resp.header(n)
                .map(str::to_string)
                .filter(|v| !v.is_empty() && v.len() < 512)
        };
        let (url, content_type) = (resp.get_url().to_string(), resp.content_type().to_string());
        let charset = resp.charset().to_string();
        let (etag, last_modified) = (header("ETag"), header("Last-Modified"));
        let body = read_bounded(resp.into_reader(), req.max_bytes)?.ok_or(NetError::TooLarge)?;
        // Keep the charset parameter: `content_type()` drops it.
        let content_type = if resp_has_charset(&charset) {
            format!("{content_type}; charset={charset}")
        } else {
            content_type
        };
        Ok(Fetched::Body(Response {
            url,
            content_type,
            body,
            etag,
            last_modified,
        }))
    }
}

/// ureq reports "utf-8" when the header names no charset; that default is not a declaration.
fn resp_has_charset(charset: &str) -> bool {
    !charset.eq_ignore_ascii_case("utf-8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::SANE_UNIX;

    #[test]
    fn classify_clock_and_tls() {
        let kind = ureq::ErrorKind::Io;
        let msg = "invalid peer certificate: NotValidYet";
        assert_eq!(classify_transport(kind, msg, 0), NetError::ClockNotSet);
        assert!(matches!(
            classify_transport(kind, msg, SANE_UNIX + 1),
            NetError::Tls(_)
        ));
        assert!(matches!(
            classify_transport(kind, "invalid peer certificate: UnknownIssuer", 0),
            NetError::Tls(_)
        ));
    }

    #[test]
    fn classify_offline_and_timeout() {
        assert_eq!(
            classify_transport(ureq::ErrorKind::Dns, "dns failed", SANE_UNIX),
            NetError::Offline
        );
        assert_eq!(
            classify_transport(ureq::ErrorKind::ConnectionFailed, "refused", SANE_UNIX),
            NetError::Offline
        );
        assert_eq!(
            classify_transport(ureq::ErrorKind::Io, "timed out reading response", SANE_UNIX),
            NetError::Timeout
        );
        assert!(matches!(
            classify_transport(ureq::ErrorKind::BadStatus, "weird", SANE_UNIX),
            NetError::Other(_)
        ));
    }

    #[test]
    fn bounded_read() {
        assert_eq!(read_bounded(&b"abc"[..], 3).unwrap(), Some(b"abc".to_vec()));
        assert_eq!(read_bounded(&b"abcd"[..], 3).unwrap(), None);
    }

    #[test]
    fn every_error_has_a_message() {
        for e in [
            NetError::Offline,
            NetError::ClockNotSet,
            NetError::Timeout,
            NetError::Http(404),
            NetError::Http(403),
            NetError::Http(429),
            NetError::Http(503),
            NetError::Http(418),
            NetError::TooLarge,
            NetError::Tls("x".into()),
            NetError::Tls("certificate expired".into()),
            NetError::Other("x".into()),
        ] {
            assert!(e.message().ends_with('.'), "{e:?}");
        }
    }
}
