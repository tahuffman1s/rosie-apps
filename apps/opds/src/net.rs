//! HTTP(S) transport. Everything goes through [`Transport`], so tests and the demo scenes run
//! on recorded files. Plain http is allowed: catalogs on a home network (Calibre, Kavita,
//! Komga) rarely have a certificate.

use std::io::{Read, Write};
use std::time::Duration;

use crate::url::Url;

/// Largest catalog document read (bytes, after decompression).
pub const MAX_FEED: usize = 8 << 20;
/// Largest cover picture read.
pub const MAX_COVER: usize = 6 << 20;
/// Largest book downloaded.
pub const MAX_BOOK: u64 = 2 << 30;
/// Before this (2024-01-01) the clock is taken as not set: certificates cannot be checked.
const CLOCK_SET_AFTER: u64 = 1_704_067_200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    /// No route, DNS failure or refused connection.
    Offline,
    ClockNotSet,
    Timeout,
    /// The server wants a user name and password (or refuses the ones given).
    Login,
    Http(u16),
    TooLarge,
    Tls(String),
    /// The answer is not what was asked for (a web page instead of a catalog or a book).
    NotCatalog,
    NotBook,
    Cancelled,
    /// Writing the file failed.
    Disk(String),
    Other(String),
}

impl NetError {
    /// A short text for the user.
    pub fn message(&self) -> String {
        match self {
            NetError::Offline => "Could not reach the catalog. Check the address and the Wi-Fi connection.".into(),
            NetError::ClockNotSet => "The device clock is not set, so secure connections fail. Set the date and time in Rosie\u{2019}s settings.".into(),
            NetError::Timeout => "The catalog did not answer in time.".into(),
            NetError::Login => "The catalog asks for a user name and password, or does not accept the ones given.".into(),
            NetError::Http(404 | 410) => "The catalog has nothing at that address (error 404).".into(),
            NetError::Http(403) => "The catalog refused the request (not allowed).".into(),
            NetError::Http(429) => "The catalog refused the request (too many requests). Try again later.".into(),
            NetError::Http(s) if *s >= 500 => format!("The catalog is having trouble (error {s}). Try again later."),
            NetError::Http(s) => format!("The catalog refused the request (error {s})."),
            NetError::TooLarge => "The catalog sent more data than this app reads.".into(),
            NetError::Tls(_) => "The secure connection to the catalog failed. Check the date and time in Rosie\u{2019}s settings.".into(),
            NetError::NotCatalog => "That address is not an OPDS catalog. Look for a link called OPDS on the site; the address often ends in /opds.".into(),
            NetError::NotBook => "The catalog sent a web page instead of the book. It may need a login.".into(),
            NetError::Cancelled => "The download was stopped.".into(),
            NetError::Disk(_) => "The book could not be saved. The storage may be full.".into(),
            NetError::Other(_) => "The request failed.".into(),
        }
    }
}

/// A user name and password for HTTP Basic authentication.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Auth {
    pub user: String,
    pub pass: String,
}

impl Auth {
    /// The value of the `Authorization` header.
    pub fn header(&self) -> String {
        format!(
            "Basic {}",
            base64(format!("{}:{}", self.user, self.pass).as_bytes())
        )
    }
}

/// Standard base64 with padding.
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub auth: Option<Auth>,
}

impl Request {
    pub fn new(url: &str, auth: Option<Auth>) -> Request {
        Request {
            url: url.to_string(),
            auth,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    /// The URL the body came from, after redirects.
    pub url: String,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(&self) -> String {
        crate::text::decode(&self.body, &self.content_type)
    }
}

/// What a download saw of its response before the body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub content_type: String,
    pub length: Option<u64>,
}

pub trait Transport: Send + Sync {
    /// A document of at most `max_bytes`.
    fn get(&self, req: &Request, max_bytes: usize) -> Result<Response, NetError>;

    /// Stream a file into `to`. `progress(bytes so far, total if known)` is called as the
    /// body arrives; when it returns false the download stops with [`NetError::Cancelled`].
    fn download(
        &self,
        req: &Request,
        to: &mut dyn Write,
        progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
    ) -> Result<Head, NetError>;
}

/// The login to send with a request for `url`: only to the catalog's own host and port, so a
/// cover or a book kept elsewhere never sees the password.
pub fn auth_for(url: &str, catalog: &str, auth: &Option<Auth>) -> Option<Auth> {
    let (u, c) = (Url::parse(url)?, Url::parse(catalog)?);
    (u.authority == c.authority && (u.scheme == c.scheme || u.scheme == "https"))
        .then(|| auth.clone())
        .flatten()
}

fn system_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The real transport: ureq with rustls.
pub struct UreqTransport {
    agent: ureq::Agent,
    /// No overall timeout: a book over slow Wi-Fi takes as long as it takes.
    slow: ureq::Agent,
}

const ACCEPT: &str = "application/atom+xml;profile=opds-catalog, application/atom+xml;q=0.9, application/opds+json;q=0.8, application/xml;q=0.7, */*;q=0.5";
const UA: &str = concat!(
    "rosie-opds/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/tahuffman1s/rosie-apps)"
);

impl Default for UreqTransport {
    fn default() -> Self {
        let base = || {
            ureq::AgentBuilder::new()
                .user_agent(UA)
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(30))
                .redirects(5)
        };
        UreqTransport {
            agent: base().timeout(Duration::from_secs(60)).build(),
            slow: base().build(),
        }
    }
}

fn classify(kind: ureq::ErrorKind, text: &str) -> NetError {
    let l = text.to_ascii_lowercase();
    if ["certificate", "tls", "handshake", "notvalidyet", "expired"]
        .iter()
        .any(|k| l.contains(k))
    {
        NetError::Tls(text.to_string())
    } else if l.contains("timed out") || l.contains("timeout") || l.contains("would block") {
        NetError::Timeout
    } else if matches!(
        kind,
        ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed
    ) {
        NetError::Offline
    } else {
        NetError::Other(text.to_string())
    }
}

impl UreqTransport {
    fn call(
        &self,
        agent: &ureq::Agent,
        req: &Request,
        accept: &str,
    ) -> Result<ureq::Response, NetError> {
        if req.url.starts_with("https://") && system_unix() < CLOCK_SET_AFTER {
            return Err(NetError::ClockNotSet);
        }
        let mut r = agent.get(&req.url).set("Accept", accept);
        if let Some(a) = &req.auth {
            r = r.set("Authorization", &a.header());
        }
        match r.call() {
            Ok(resp) => Ok(resp),
            Err(ureq::Error::Status(401, _)) => Err(NetError::Login),
            Err(ureq::Error::Status(status, _)) => Err(NetError::Http(status)),
            Err(ureq::Error::Transport(t)) => Err(classify(t.kind(), &t.to_string())),
        }
    }
}

/// `content_type()` drops the charset parameter; put a declared one back.
fn full_type(resp: &ureq::Response) -> String {
    let (t, c) = (resp.content_type().to_string(), resp.charset().to_string());
    if c.eq_ignore_ascii_case("utf-8") {
        t
    } else {
        format!("{t}; charset={c}")
    }
}

impl Transport for UreqTransport {
    fn get(&self, req: &Request, max_bytes: usize) -> Result<Response, NetError> {
        let resp = self.call(&self.agent, req, ACCEPT)?;
        let (url, content_type) = (resp.get_url().to_string(), full_type(&resp));
        let mut body = Vec::new();
        resp.into_reader()
            .take(max_bytes as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|e| classify(ureq::ErrorKind::Io, &e.to_string()))?;
        if body.len() > max_bytes {
            return Err(NetError::TooLarge);
        }
        Ok(Response {
            url,
            content_type,
            body,
        })
    }

    fn download(
        &self,
        req: &Request,
        to: &mut dyn Write,
        progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
    ) -> Result<Head, NetError> {
        let resp = self.call(&self.slow, req, "*/*")?;
        let length = resp
            .header("Content-Length")
            .and_then(|l| l.trim().parse::<u64>().ok());
        let head = Head {
            content_type: resp.content_type().to_ascii_lowercase(),
            length,
        };
        if length.is_some_and(|l| l > MAX_BOOK) {
            return Err(NetError::TooLarge);
        }
        copy(resp.into_reader(), to, length, progress)?;
        Ok(head)
    }
}

/// Copy a body into a file in pieces, reporting progress.
pub fn copy(
    mut from: impl Read,
    to: &mut dyn Write,
    total: Option<u64>,
    progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
) -> Result<u64, NetError> {
    let mut buf = vec![0u8; 64 << 10];
    let mut got = 0u64;
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(classify(ureq::ErrorKind::Io, &e.to_string())),
        };
        to.write_all(&buf[..n])
            .map_err(|e| NetError::Disk(e.to_string()))?;
        got += n as u64;
        if got > MAX_BOOK {
            return Err(NetError::TooLarge);
        }
        if !progress(got, total) {
            return Err(NetError::Cancelled);
        }
    }
    Ok(got)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_auth_header() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(
            Auth {
                user: "Aladdin".into(),
                pass: "open sesame".into()
            }
            .header(),
            "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
        );
    }

    #[test]
    fn the_password_goes_only_to_the_catalog() {
        let a = Some(Auth {
            user: "u".into(),
            pass: "p".into(),
        });
        let cat = "http://nas.local:8083/opds";
        assert!(auth_for("http://nas.local:8083/opds/new", cat, &a).is_some());
        assert!(auth_for("https://nas.local:8083/get/1.epub", cat, &a).is_some());
        assert!(
            auth_for("http://nas.local:9000/cover.jpg", cat, &a).is_none(),
            "another port is another server"
        );
        assert!(auth_for("https://covers.example/1.jpg", cat, &a).is_none());
        assert!(
            auth_for("http://nas.local/x", "https://nas.local/opds", &a).is_none(),
            "never from https down to http"
        );
        assert!(auth_for("http://nas.local:8083/opds", cat, &None).is_none());
    }

    #[test]
    fn copy_reports_and_stops() {
        let data = vec![7u8; 200_000];
        let mut out = Vec::new();
        let mut seen = Vec::new();
        assert_eq!(
            copy(&data[..], &mut out, Some(200_000), &mut |g, t| {
                seen.push((g, t));
                true
            }),
            Ok(200_000)
        );
        assert_eq!(out.len(), 200_000);
        assert_eq!(seen.last(), Some(&(200_000, Some(200_000))));
        let mut out = Vec::new();
        assert_eq!(
            copy(&data[..], &mut out, None, &mut |_, _| false),
            Err(NetError::Cancelled)
        );
    }

    #[test]
    fn every_error_has_a_message() {
        for e in [
            NetError::Offline,
            NetError::ClockNotSet,
            NetError::Timeout,
            NetError::Login,
            NetError::Http(404),
            NetError::Http(403),
            NetError::Http(429),
            NetError::Http(503),
            NetError::Http(418),
            NetError::TooLarge,
            NetError::Tls("x".into()),
            NetError::NotCatalog,
            NetError::NotBook,
            NetError::Cancelled,
            NetError::Disk("x".into()),
            NetError::Other("x".into()),
        ] {
            assert!(e.message().ends_with('.'), "{e:?}");
        }
    }
}
