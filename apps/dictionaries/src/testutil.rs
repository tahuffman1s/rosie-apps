//! Test helpers shared by several modules.

use crate::net::{NetError, Response, Transport};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Mutex;

/// Deterministic pseudo-random bytes.
pub(crate) fn pattern(n: usize) -> Vec<u8> {
    let mut x: u32 = 0x1234_5678;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

pub(crate) fn sha_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A closure for `fetch_verified`'s space check that always reports `bytes` free.
pub(crate) fn free_fn(bytes: u64) -> impl Fn(&Path) -> io::Result<u64> {
    move |_| Ok(bytes)
}

#[derive(Default)]
struct Inner {
    files: HashMap<String, (u16, Vec<u8>)>,
    ignore_range: bool,
    /// Answer every ranged request with 416.
    range_416: bool,
    fail_all: Option<NetError>,
    fail_url: HashMap<String, NetError>,
    /// One-shot: the next body that is served errors (connection reset) after N bytes.
    cut_next: Option<usize>,
    /// Added to the number of body bytes actually served (negative: ends early
    /// with a clean EOF; positive: pads with zeros).
    body_adjust: i64,
    /// Overrides the Content-Range start of 206 responses.
    lie_range_start: Option<u64>,
    log: Vec<(String, u64)>,
}

/// An in-memory HTTP server. Honours `Range` unless told not to.
#[derive(Default)]
pub(crate) struct FakeTransport {
    inner: Mutex<Inner>,
}

struct Body {
    data: Vec<u8>,
    pos: usize,
    /// Fail with ConnectionReset once `pos` reaches this.
    reset_at: Option<usize>,
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.reset_at.is_some_and(|r| self.pos >= r) {
            return Err(io::Error::from(io::ErrorKind::ConnectionReset));
        }
        let mut end = self.data.len();
        if let Some(r) = self.reset_at {
            end = end.min(r);
        }
        let n = buf.len().min(end - self.pos);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[allow(dead_code)]
impl FakeTransport {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn with_file(self, url: &str, bytes: &[u8]) -> Self {
        self.set_file(url, bytes);
        self
    }

    pub(crate) fn set_file(&self, url: &str, bytes: &[u8]) {
        self.inner
            .lock()
            .unwrap()
            .files
            .insert(url.to_string(), (200, bytes.to_vec()));
    }

    /// Answer `url` with a bare status and an empty body (404, 503, ...).
    pub(crate) fn set_status(&self, url: &str, status: u16) {
        self.inner
            .lock()
            .unwrap()
            .files
            .insert(url.to_string(), (status, Vec::new()));
    }

    pub(crate) fn range_416(&self, yes: bool) {
        self.inner.lock().unwrap().range_416 = yes;
    }

    pub(crate) fn ignore_range(&self, yes: bool) {
        self.inner.lock().unwrap().ignore_range = yes;
    }

    /// Every request fails with `e` (None: back to normal).
    pub(crate) fn fail_with(&self, e: Option<NetError>) {
        self.inner.lock().unwrap().fail_all = e;
    }

    pub(crate) fn fail_url(&self, url: &str, e: NetError) {
        self.inner
            .lock()
            .unwrap()
            .fail_url
            .insert(url.to_string(), e);
    }

    /// The next served body drops (connection reset) after `n` bytes.
    pub(crate) fn cut_next(&self, n: usize) {
        self.inner.lock().unwrap().cut_next = Some(n);
    }

    pub(crate) fn body_adjust(&self, delta: i64) {
        self.inner.lock().unwrap().body_adjust = delta;
    }

    pub(crate) fn lie_range_start(&self, start: Option<u64>) {
        self.inner.lock().unwrap().lie_range_start = start;
    }

    /// (url, from) of every request so far.
    pub(crate) fn requests(&self) -> Vec<(String, u64)> {
        self.inner.lock().unwrap().log.clone()
    }

    pub(crate) fn request_count(&self) -> usize {
        self.inner.lock().unwrap().log.len()
    }
}

impl Transport for FakeTransport {
    fn get(&self, url: &str, from: u64) -> Result<Response, NetError> {
        let mut g = self.inner.lock().unwrap();
        g.log.push((url.to_string(), from));
        if let Some(e) = g.fail_all.clone() {
            return Err(e);
        }
        if let Some(e) = g.fail_url.get(url).cloned() {
            return Err(e);
        }
        let bare = |status| {
            Ok(Response {
                status,
                len: Some(0),
                range_start: None,
                body: Box::new(io::empty()),
            })
        };
        let Some((status, data)) = g.files.get(url).cloned() else {
            return bare(404);
        };
        if status != 200 {
            return bare(status);
        }
        if from > 0 && g.range_416 {
            return bare(416);
        }
        let total = data.len() as u64;
        let (status, start) = if from > 0 && !g.ignore_range {
            if from >= total {
                return bare(416);
            }
            (206, from)
        } else {
            (200, 0)
        };
        let mut body = data[start as usize..].to_vec();
        if g.body_adjust < 0 {
            let cut = body.len().saturating_sub((-g.body_adjust) as usize);
            body.truncate(cut);
        } else {
            body.extend(std::iter::repeat_n(0u8, g.body_adjust as usize));
        }
        let len = Some(body.len() as u64);
        let range_start = (status == 206).then(|| g.lie_range_start.unwrap_or(start));
        let reset_at = g.cut_next.take();
        Ok(Response {
            status,
            len,
            range_start,
            body: Box::new(Body {
                data: body,
                pos: 0,
                reset_at,
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(r: Response) -> io::Result<Vec<u8>> {
        let mut v = Vec::new();
        let mut b = r.body;
        b.read_to_end(&mut v).map(|_| v)
    }

    #[test]
    fn range_and_cut() {
        let data = pattern(1000);
        let t = FakeTransport::new().with_file("u", &data);
        let r = t.get("u", 0).unwrap();
        assert_eq!((r.status, r.len), (200, Some(1000)));
        let r = t.get("u", 400).unwrap();
        assert_eq!(
            (r.status, r.range_start, r.len),
            (206, Some(400), Some(600))
        );
        assert_eq!(read_all(r).unwrap(), data[400..]);
        assert_eq!(t.get("u", 1000).unwrap().status, 416);
        assert_eq!(t.get("nope", 0).unwrap().status, 404);
        t.cut_next(10);
        assert!(read_all(t.get("u", 0).unwrap()).is_err());
        assert_eq!(read_all(t.get("u", 0).unwrap()).unwrap().len(), 1000);
        assert_eq!(t.request_count(), 6);
    }
}
