//! Test helpers: an in-memory transport and fixtures.

use crate::net::{NetError, Response, Transport};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::sync::Mutex;

pub fn sha(d: &[u8]) -> String {
    crate::download::hex(&Sha256::digest(d))
}

/// Deterministic pseudo-random bytes.
pub fn blob(n: usize) -> Vec<u8> {
    let mut x = 0x2545F491u32;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

/// Bitter-Regular from the Rosie checkout, if present.
pub fn bitter() -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../rosie/assets/fonts/Bitter-Regular.ttf");
    p.exists().then_some(p)
}

struct Cut(Cursor<Vec<u8>>);

impl Read for Cut {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.0.read(buf)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionReset,
                "cut",
            ));
        }
        Ok(n)
    }
}

#[derive(Default)]
struct Inner {
    files: HashMap<String, Vec<u8>>,
    ranges: bool,
    hide_len: bool,
    cut_after: Option<usize>,
    status_once: Option<u16>,
    fail_urls: HashMap<String, NetError>,
    log: Vec<(String, u64)>,
    served: u64,
}

pub struct FakeTransport(Mutex<Inner>);

impl FakeTransport {
    pub fn new() -> Self {
        FakeTransport(Mutex::new(Inner {
            ranges: true,
            ..Default::default()
        }))
    }
    pub fn with(self, url: &str, data: Vec<u8>) -> Self {
        self.0.lock().unwrap().files.insert(url.into(), data);
        self
    }
    pub fn put(&self, url: &str, data: Vec<u8>) {
        self.0.lock().unwrap().files.insert(url.into(), data);
    }
    pub fn set_ranges(&self, on: bool) {
        self.0.lock().unwrap().ranges = on;
    }
    pub fn hide_length(&self) {
        self.0.lock().unwrap().hide_len = true;
    }
    /// The next body is cut (connection reset) after `n` bytes.
    pub fn cut_next_after(&self, n: usize) {
        self.0.lock().unwrap().cut_after = Some(n);
    }
    pub fn force_status_once(&self, s: u16) {
        self.0.lock().unwrap().status_once = Some(s);
    }
    pub fn fail(&self, url: &str, e: NetError) {
        self.0.lock().unwrap().fail_urls.insert(url.into(), e);
    }
    pub fn clear_failures(&self) {
        self.0.lock().unwrap().fail_urls.clear();
    }
    pub fn requests(&self) -> Vec<(String, u64)> {
        self.0.lock().unwrap().log.clone()
    }
    pub fn bytes_served(&self) -> u64 {
        self.0.lock().unwrap().served
    }
}

impl Transport for FakeTransport {
    fn get(&self, url: &str, from: u64) -> Result<Response, NetError> {
        let mut g = self.0.lock().unwrap();
        g.log.push((url.to_string(), from));
        if let Some(e) = g.fail_urls.get(url) {
            return Err(e.clone());
        }
        let empty = || -> Box<dyn Read + Send> { Box::new(Cursor::new(Vec::new())) };
        if let Some(s) = g.status_once.take() {
            return Ok(Response {
                status: s,
                len: None,
                range_start: None,
                body: empty(),
            });
        }
        let Some(data) = g.files.get(url).cloned() else {
            return Ok(Response {
                status: 404,
                len: None,
                range_start: None,
                body: empty(),
            });
        };
        let (status, start) = if from > 0 && g.ranges {
            if from > data.len() as u64 {
                return Ok(Response {
                    status: 416,
                    len: None,
                    range_start: None,
                    body: empty(),
                });
            }
            (206, from as usize)
        } else {
            (200, 0)
        };
        let mut body = data[start..].to_vec();
        let len = (!g.hide_len).then_some(body.len() as u64);
        let cut = g.cut_after.take();
        if let Some(n) = cut {
            body.truncate(n);
        }
        g.served += body.len() as u64;
        let body: Box<dyn Read + Send> = if cut.is_some() {
            Box::new(Cut(Cursor::new(body)))
        } else {
            Box::new(Cursor::new(body))
        };
        Ok(Response {
            status,
            len,
            range_start: (status == 206).then_some(start as u64),
            body,
        })
    }
}
