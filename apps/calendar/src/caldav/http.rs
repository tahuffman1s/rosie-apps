//! HTTP transport for CalDAV: the [`Transport`] trait, request/response types,
//! the user-facing [`NetError`] classification and the `ureq` implementation.
//!
//! The ureq implementation (same stack as `rosie-update`: rustls + webpki roots)
//! adds what CalDAV needs and ureq does not do: custom methods (PROPFIND, REPORT),
//! manual redirects (at most 5 hops; https to http downgrades are refused; the
//! `Authorization` header follows a redirect only to the same origin or to an https
//! host of the same registrable domain, see [`auth_allowed`], and is dropped for good
//! once a hop leaves that domain), timeouts
//! (connect 15 s, read/write 60 s) and retries with exponential backoff (1, 2, 4 s)
//! for timeouts, connection resets, 429 and 502/503/504 honouring `Retry-After`
//! (capped at 60 s). The sleep function is injectable so tests run instantly.
//!
//! Credentials are never part of a URL or a header list: they travel in
//! [`Req::auth`] as a [`Secret`] (Debug/Display print `***`) and the Basic header is
//! built per request inside the transport.

use base64::Engine;
use std::fmt;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;
use url::Url;

/// A password. `Debug` and `Display` print `***`; use [`Secret::expose`] deliberately.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Secret {
        Secret(s.into())
    }
    /// The clear text. Only for building the Basic header or storing the secret file.
    pub fn expose(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}
impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// HTTP Basic credentials.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credentials {
    pub user: String,
    pub pass: Secret,
}

/// One HTTP request. `url` is absolute and carries no user info.
#[derive(Clone, Debug)]
pub struct Req {
    pub method: String,
    pub url: String,
    /// Extra headers (never `Authorization`; use `auth`).
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub auth: Option<Credentials>,
}

/// One HTTP response (the final one, after redirects).
#[derive(Clone, Debug)]
pub struct Resp {
    pub status: u16,
    /// Header names lower-cased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The URL that produced this response (differs from the request after redirects).
    pub url: String,
}

impl Resp {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    pub fn etag(&self) -> Option<String> {
        self.header("etag")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Anything that can perform HTTP requests (ureq in production, mocks in tests).
/// Returns `Ok` for every HTTP status (also 4xx/5xx); `Err` only when no response came.
pub trait Transport: Send + Sync {
    fn request(&self, req: &Req) -> Result<Resp, NetError>;
}

/// Failure classes, each with a one-line message for the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    /// No network or the server name does not resolve.
    Offline,
    /// Connection refused, unreachable or dropped.
    Connect,
    /// Certificate untrusted/expired/not yet valid, handshake failed.
    Tls {
        detail: String,
    },
    Timeout,
    /// 401.
    Auth,
    /// 403.
    Forbidden,
    /// 404 or a wrong URL.
    NotFound,
    /// The server answered but is not a CalDAV server (or has no calendars).
    NotCalDav,
    /// Any other HTTP status.
    Http(u16),
    /// Unparseable or unexpected reply.
    Protocol(String),
    /// `http://` without the explicit allow flag.
    InsecureNotAllowed,
    /// Google accounts need OAuth.
    GoogleUnsupported,
    /// Bad user input (empty address, malformed URL).
    BadInput(String),
}

/// System clocks before this are considered unset (2025-01-01 UTC).
pub const CLOCK_SANE_AFTER: i64 = 1_735_689_600;

impl NetError {
    /// Short one-line English message for the UI.
    pub fn message(&self) -> String {
        match self {
            NetError::Offline => "No network or server not found. Check Wi-Fi.".into(),
            NetError::Connect => "Cannot connect to the server.".into(),
            NetError::Tls { detail } => format!("Secure connection failed: {detail}."),
            NetError::Timeout => "The server took too long to answer.".into(),
            NetError::Auth => "Wrong user name or password.".into(),
            NetError::Forbidden => "The server refused access (403).".into(),
            NetError::NotFound => "Not found. Check the server address.".into(),
            NetError::NotCalDav => "This address is not a CalDAV server.".into(),
            NetError::Http(s) => format!("Server error (HTTP {s})."),
            NetError::Protocol(s) => format!("Unexpected server reply: {s}."),
            NetError::InsecureNotAllowed => "Plain http:// is blocked. Use https://.".into(),
            NetError::GoogleUnsupported => {
                "Google Calendar needs OAuth sign-in, which this app does not support.".into()
            }
            NetError::BadInput(s) => s.clone(),
        }
    }

    /// Like [`message`](Self::message), but a TLS failure on a clock before
    /// 2025-01-01 says the clock is not set (certificates look "not yet valid").
    pub fn message_at(&self, now_unix: i64) -> String {
        match self {
            NetError::Tls { .. } if now_unix < CLOCK_SANE_AFTER => {
                "Secure connection failed: the clock is not set.".into()
            }
            _ => self.message(),
        }
    }

    /// Worth retrying later without user action.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            NetError::Offline | NetError::Connect | NetError::Timeout | NetError::Http(500..=599)
        )
    }
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}
impl std::error::Error for NetError {}

/// Map a non-success status to its error class.
pub fn status_error(status: u16) -> NetError {
    match status {
        401 => NetError::Auth,
        403 => NetError::Forbidden,
        404 | 410 => NetError::NotFound,
        s => NetError::Http(s),
    }
}

/// Settings of the ureq transport.
#[derive(Clone)]
pub struct HttpConfig {
    pub allow_http: bool,
    pub max_body: usize,
    pub max_redirects: usize,
    pub max_retries: u32,
    pub connect_timeout: Duration,
    pub io_timeout: Duration,
    /// Custom TLS client configuration (tests trust a self-signed root with it).
    pub tls_config: Option<Arc<rustls::ClientConfig>>,
    /// Called with each backoff delay; tests replace it to run instantly.
    pub sleep: Arc<dyn Fn(Duration) + Send + Sync>,
}

impl HttpConfig {
    pub fn new(allow_http: bool) -> HttpConfig {
        HttpConfig {
            allow_http,
            max_body: 32 * 1024 * 1024,
            max_redirects: 5,
            max_retries: 3,
            connect_timeout: Duration::from_secs(15),
            io_timeout: Duration::from_secs(60),
            tls_config: None,
            sleep: Arc::new(std::thread::sleep),
        }
    }
}

/// The production transport.
pub struct UreqTransport {
    agent: ureq::Agent,
    cfg: HttpConfig,
}

impl UreqTransport {
    pub fn new(cfg: HttpConfig) -> UreqTransport {
        let mut b = ureq::AgentBuilder::new();
        if let Some(t) = &cfg.tls_config {
            b = b.tls_config(t.clone());
        }
        let agent = b
            .redirects(0)
            .timeout_connect(cfg.connect_timeout)
            .timeout_read(cfg.io_timeout)
            .timeout_write(cfg.io_timeout)
            .user_agent("rosie-calendar")
            .build();
        UreqTransport { agent, cfg }
    }

    fn check_scheme(&self, u: &Url) -> Result<(), NetError> {
        match u.scheme() {
            "https" => Ok(()),
            "http" if self.cfg.allow_http => Ok(()),
            "http" => Err(NetError::InsecureNotAllowed),
            s => Err(NetError::Protocol(format!("unsupported scheme {s}"))),
        }
    }

    /// One attempt including redirects.
    fn once(&self, req: &Req) -> Result<Resp, NetError> {
        let mut url = Url::parse(&req.url)
            .map_err(|_| NetError::BadInput("Invalid server address.".into()))?;
        let first = url.clone();
        let mut send_auth = true;
        let mut hops = 0;
        loop {
            self.check_scheme(&url)?;
            let mut r = self.agent.request(&req.method, url.as_str());
            for (k, v) in &req.headers {
                r = r.set(k, v);
            }
            if let Some(c) = &req.auth {
                if send_auth && !auth_allowed(&first, &url) {
                    send_auth = false; // never resumed, even if a later hop comes back
                }
                if send_auth {
                    let tok = base64::engine::general_purpose::STANDARD.encode(format!(
                        "{}:{}",
                        c.user,
                        c.pass.expose()
                    ));
                    r = r.set("Authorization", &format!("Basic {tok}"));
                }
            }
            let result = if req.body.is_empty() && req.method == "GET" {
                r.call()
            } else {
                r.send_bytes(&req.body)
            };
            let resp = match result {
                Ok(r) => r,
                Err(ureq::Error::Status(_, r)) => r,
                Err(ureq::Error::Transport(t)) => return Err(classify(&t)),
            };
            let status = resp.status();
            let headers: Vec<(String, String)> = resp
                .headers_names()
                .into_iter()
                .filter_map(|n| {
                    resp.header(&n)
                        .map(|v| (n.to_ascii_lowercase(), v.to_string()))
                })
                .collect();
            let find = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
            let redirect = matches!(status, 301 | 302 | 303 | 307 | 308)
                && matches!(
                    req.method.as_str(),
                    "GET" | "HEAD" | "PROPFIND" | "REPORT" | "OPTIONS"
                );
            if redirect {
                if let Some(loc) = find("location") {
                    hops += 1;
                    if hops > self.cfg.max_redirects {
                        return Err(NetError::Protocol("too many redirects".into()));
                    }
                    let next = url
                        .join(&loc)
                        .map_err(|_| NetError::Protocol("bad redirect".into()))?;
                    if url.scheme() == "https" && next.scheme() == "http" {
                        return Err(NetError::Protocol(
                            "redirect from https to http refused".into(),
                        ));
                    }
                    url = next;
                    continue;
                }
            }
            let mut body = Vec::new();
            let mut rd = resp.into_reader().take(self.cfg.max_body as u64 + 1);
            if let Err(e) = rd.read_to_end(&mut body) {
                return Err(classify_io(&e));
            }
            if body.len() > self.cfg.max_body {
                return Err(NetError::Protocol("reply too large".into()));
            }
            return Ok(Resp {
                status,
                headers,
                body,
                url: url.to_string(),
            });
        }
    }
}

/// Registrable domain of a host: the last two labels, or three when the second-to-last
/// is a short public-suffix-like label (`co`, `com`, `org`, `net`, `ac`, `gov`, `edu`)
/// under a two-letter TLD (`example.co.uk`). IP addresses and single labels are returned whole.
pub fn registrable_domain(host: &str) -> String {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    if h.parse::<std::net::IpAddr>().is_ok() || h.starts_with('[') {
        return h;
    }
    let labels: Vec<&str> = h.split('.').collect();
    let n = labels.len();
    if n < 2 {
        return h;
    }
    let short_sld = matches!(
        labels[n - 2],
        "co" | "com" | "org" | "net" | "ac" | "gov" | "edu"
    );
    let take = if n >= 3 && labels[n - 1].len() == 2 && short_sld {
        3
    } else {
        2
    };
    labels[n - take..].join(".")
}

/// May the credentials sent to `first` also go to `next` (a redirect target)?
/// Same origin: yes. Otherwise only to an https target whose host is the same host or
/// shares the registrable domain (`example.com` to `caldav.example.com`).
pub fn auth_allowed(first: &Url, next: &Url) -> bool {
    if super::util::origin(first) == super::util::origin(next) {
        return true;
    }
    if next.scheme() != "https" {
        return false;
    }
    match (first.host_str(), next.host_str()) {
        (Some(a), Some(b)) => {
            a.eq_ignore_ascii_case(b) || registrable_domain(a) == registrable_domain(b)
        }
        _ => false,
    }
}

fn retry_after(resp: &Resp) -> Option<Duration> {
    resp.header("retry-after")?
        .trim()
        .parse::<u64>()
        .ok()
        .map(|s| Duration::from_secs(s.min(60)))
}

impl Transport for UreqTransport {
    fn request(&self, req: &Req) -> Result<Resp, NetError> {
        let mut attempt = 0u32;
        loop {
            let delay = Duration::from_secs(1 << attempt.min(6));
            match self.once(req) {
                Ok(resp)
                    if matches!(resp.status, 429 | 500 | 502 | 503 | 504)
                        && attempt < self.cfg.max_retries =>
                {
                    (self.cfg.sleep)(retry_after(&resp).unwrap_or(delay));
                }
                Err(NetError::Timeout) | Err(NetError::Connect)
                    if attempt < self.cfg.max_retries =>
                {
                    (self.cfg.sleep)(delay);
                }
                other => return other,
            }
            attempt += 1;
        }
    }
}

fn chain_has_kind(
    e: &(dyn std::error::Error + 'static),
    f: &dyn Fn(&std::io::Error) -> bool,
) -> bool {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(c) = cur {
        if let Some(io) = c.downcast_ref::<std::io::Error>() {
            if f(io) {
                return true;
            }
        }
        cur = c.source();
    }
    false
}

fn tls_detail(msg: &str) -> Option<String> {
    let m = msg.to_ascii_lowercase();
    let d = if m.contains("notvalidyet") || m.contains("not valid yet") {
        "certificate not yet valid"
    } else if m.contains("expired") {
        "certificate expired"
    } else if m.contains("unknownissuer") || m.contains("unknown issuer") || m.contains("untrusted")
    {
        "certificate not trusted"
    } else if m.contains("notvalidforname") || m.contains("not valid for name") {
        "certificate is for another name"
    } else if m.contains("certificate")
        || m.contains("tls")
        || m.contains("handshake")
        || m.contains("rustls")
    {
        "handshake failed"
    } else {
        return None;
    };
    Some(d.to_string())
}

fn classify(t: &ureq::Transport) -> NetError {
    use ureq::ErrorKind::*;
    let mut text = t.to_string();
    if let Some(m) = t.message() {
        text.push(' ');
        text.push_str(m);
    }
    let mut cur: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(t);
    while let Some(c) = cur {
        text.push(' ');
        text.push_str(&c.to_string());
        cur = c.source();
    }
    if let Some(detail) = tls_detail(&text) {
        return NetError::Tls { detail };
    }
    match t.kind() {
        Dns => NetError::Offline,
        InsecureRequestHttpsOnly => NetError::InsecureNotAllowed,
        InvalidUrl | UnknownScheme => NetError::BadInput("Invalid server address.".into()),
        TooManyRedirects => NetError::Protocol("too many redirects".into()),
        BadStatus | BadHeader => NetError::Protocol("bad HTTP reply".into()),
        _ => {
            let timed = chain_has_kind(t, &|e| {
                matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                )
            }) || text.to_ascii_lowercase().contains("timed out");
            if timed {
                NetError::Timeout
            } else if matches!(t.kind(), ConnectionFailed | Io) {
                NetError::Connect
            } else {
                NetError::Protocol(t.kind().to_string())
            }
        }
    }
}

fn classify_io(e: &std::io::Error) -> NetError {
    match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => NetError::Timeout,
        _ => NetError::Connect,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_is_masked() {
        let s = Secret::new("hunter2");
        assert_eq!(format!("{s:?} {s}"), "*** ***");
        let c = Credentials {
            user: "u".into(),
            pass: s,
        };
        assert!(!format!("{c:?}").contains("hunter2"));
    }

    #[test]
    fn clock_message() {
        let e = NetError::Tls {
            detail: "certificate not yet valid".into(),
        };
        assert!(e.message_at(1000).contains("clock is not set"));
        assert!(e.message_at(CLOCK_SANE_AFTER + 1).contains("not yet valid"));
        assert_eq!(NetError::Auth.message_at(0), "Wrong user name or password.");
    }

    #[test]
    fn registrable_domains_and_auth_rule() {
        assert_eq!(registrable_domain("caldav.example.com"), "example.com");
        assert_eq!(registrable_domain("a.b.example.co.uk"), "example.co.uk");
        assert_eq!(registrable_domain("example.com.au"), "example.com.au");
        assert_eq!(registrable_domain("127.0.0.1"), "127.0.0.1");
        assert_eq!(registrable_domain("localhost"), "localhost");
        let u = |s: &str| Url::parse(s).unwrap();
        assert!(auth_allowed(
            &u("https://example.com/"),
            &u("https://caldav.example.com/x")
        ));
        assert!(auth_allowed(
            &u("https://dav.example.com/"),
            &u("https://example.com/")
        ));
        assert!(auth_allowed(
            &u("https://cal.example.co.uk/"),
            &u("https://dav.example.co.uk/")
        ));
        assert!(!auth_allowed(
            &u("https://a.co.uk/"),
            &u("https://b.co.uk/")
        ));
        assert!(!auth_allowed(
            &u("https://example.com/"),
            &u("https://example.org/")
        ));
        assert!(!auth_allowed(
            &u("https://example.com/"),
            &u("https://evilexample.com/")
        ));
        assert!(!auth_allowed(
            &u("https://example.com/"),
            &u("https://example.com.evil.net/")
        ));
        assert!(
            !auth_allowed(&u("https://example.com/"), &u("http://caldav.example.com/")),
            "never over http"
        );
        assert!(!auth_allowed(
            &u("https://10.0.0.1/"),
            &u("https://10.0.0.2/")
        ));
        assert!(auth_allowed(
            &u("http://127.0.0.1:1/"),
            &u("http://127.0.0.1:1/y")
        ));
    }

    #[test]
    fn tls_text() {
        assert_eq!(
            tls_detail("invalid peer certificate: UnknownIssuer").as_deref(),
            Some("certificate not trusted")
        );
        assert_eq!(tls_detail("connection refused"), None);
    }
}
