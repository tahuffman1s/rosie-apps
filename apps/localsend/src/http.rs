//! Minimal HTTP/1.1 for the LocalSend API (request/response parsing, bodies, query strings).

use crate::{Error, Result};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};

pub trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

const MAX_HEADER_LINE: usize = 16 * 1024;
const MAX_HEADERS: usize = 100;

#[derive(Debug)]
pub struct Head {
    /// Request: method. Response: empty.
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    /// Response status (0 for requests).
    pub status: u16,
    pub headers: HashMap<String, String>,
}

impl Head {
    pub fn content_length(&self) -> Option<u64> {
        self.headers
            .get("content-length")
            .and_then(|v| v.trim().parse().ok())
    }
    pub fn chunked(&self) -> bool {
        self.headers
            .get("transfer-encoding")
            .map(|v| v.to_ascii_lowercase().contains("chunked"))
            .unwrap_or(false)
    }
    pub fn wants_close(&self) -> bool {
        self.headers
            .get("connection")
            .map(|v| v.eq_ignore_ascii_case("close"))
            .unwrap_or(false)
    }
}

fn read_line<R: BufRead>(r: &mut R) -> Result<Option<String>> {
    let mut buf = Vec::new();
    loop {
        let (done, used) = {
            let avail = r.fill_buf()?;
            if avail.is_empty() {
                return if buf.is_empty() {
                    Ok(None)
                } else {
                    Err(Error::Http("eof in line".into()))
                };
            }
            match avail.iter().position(|&b| b == b'\n') {
                Some(i) => {
                    buf.extend_from_slice(&avail[..i]);
                    (true, i + 1)
                }
                None => {
                    buf.extend_from_slice(avail);
                    (false, avail.len())
                }
            }
        };
        r.consume(used);
        if buf.len() > MAX_HEADER_LINE {
            return Err(Error::Http("line too long".into()));
        }
        if done {
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
            return Ok(Some(String::from_utf8_lossy(&buf).into_owned()));
        }
    }
}

fn read_headers<R: BufRead>(r: &mut R) -> Result<HashMap<String, String>> {
    let mut h = HashMap::new();
    loop {
        let l = read_line(r)?.ok_or_else(|| Error::Http("eof in headers".into()))?;
        if l.is_empty() {
            return Ok(h);
        }
        if h.len() >= MAX_HEADERS {
            return Err(Error::Http("too many headers".into()));
        }
        if let Some((k, v)) = l.split_once(':') {
            h.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
}

/// Read a request head; `Ok(None)` on clean EOF before any byte.
pub fn read_request<R: BufRead>(r: &mut R) -> Result<Option<Head>> {
    let line = match read_line(r)? {
        Some(l) if l.is_empty() => match read_line(r)? {
            Some(l) => l,
            None => return Ok(None),
        },
        Some(l) => l,
        None => return Ok(None),
    };
    let mut it = line.split_whitespace();
    let (m, target) = match (it.next(), it.next()) {
        (Some(m), Some(t)) => (m.to_string(), t.to_string()),
        _ => return Err(Error::Http("bad request line".into())),
    };
    let (path, q) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), parse_query(q)),
        None => (target, HashMap::new()),
    };
    let headers = read_headers(r)?;
    Ok(Some(Head {
        method: m,
        path,
        query: q,
        status: 0,
        headers,
    }))
}

pub fn read_response_head<R: BufRead>(r: &mut R) -> Result<Head> {
    let line = read_line(r)?.ok_or_else(|| Error::Http("eof before response".into()))?;
    let status = line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::Http("bad status line".into()))?;
    let headers = read_headers(r)?;
    Ok(Head {
        method: String::new(),
        path: String::new(),
        query: HashMap::new(),
        status,
        headers,
    })
}

/// Body of a message: content-length, chunked, or (responses without either) until EOF.
pub struct Body<'a, R: BufRead> {
    r: &'a mut R,
    mode: Mode,
}

enum Mode {
    Len(u64),
    Chunked { left: u64, done: bool },
    Eof,
}

impl<'a, R: BufRead> Body<'a, R> {
    pub fn new(r: &'a mut R, head: &Head, is_response: bool) -> Self {
        let mode = if head.chunked() {
            Mode::Chunked {
                left: 0,
                done: false,
            }
        } else if let Some(n) = head.content_length() {
            Mode::Len(n)
        } else if is_response && head.status != 204 {
            Mode::Eof
        } else {
            Mode::Len(0)
        };
        Body { r, mode }
    }

    pub fn read_all(mut self, max: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = self.read(&mut buf)?;
            if n == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&buf[..n]);
            if out.len() > max {
                return Err(Error::Http("body too large".into()));
            }
        }
    }

    /// Discard the rest (to keep the connection usable).
    pub fn drain(mut self) -> Result<()> {
        std::io::copy(&mut self, &mut std::io::sink())?;
        Ok(())
    }
}

impl<R: BufRead> Read for Body<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match &mut self.mode {
            Mode::Len(left) => {
                if *left == 0 || buf.is_empty() {
                    return Ok(0);
                }
                let max = buf.len().min(*left as usize);
                let n = self.r.read(&mut buf[..max])?;
                if n == 0 {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                *left -= n as u64;
                Ok(n)
            }
            Mode::Eof => self.r.read(buf),
            Mode::Chunked { left, done } => {
                if *done {
                    return Ok(0);
                }
                if *left == 0 {
                    let bad = |m: &str| {
                        std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string())
                    };
                    let line = read_line(self.r)
                        .map_err(|e| bad(&e.to_string()))?
                        .ok_or_else(|| bad("eof"))?;
                    let sz = line.split(';').next().unwrap_or("").trim();
                    let n = u64::from_str_radix(sz, 16).map_err(|_| bad("bad chunk size"))?;
                    if n == 0 {
                        // trailers
                        while let Some(l) = read_line(self.r).map_err(|e| bad(&e.to_string()))? {
                            if l.is_empty() {
                                break;
                            }
                        }
                        *done = true;
                        return Ok(0);
                    }
                    *left = n;
                }
                let max = buf.len().min(*left as usize);
                let n = self.r.read(&mut buf[..max])?;
                if n == 0 {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                *left -= n as u64;
                if *left == 0 {
                    let _ = read_line(self.r); // CRLF after chunk
                }
                Ok(n)
            }
        }
    }
}

pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        _ => "Internal Server Error",
    }
}

pub fn write_response<W: Write>(w: &mut W, status: u16, body: &[u8], close: bool) -> Result<()> {
    let mut head = format!("HTTP/1.1 {} {}\r\n", status, reason(status));
    if !body.is_empty() {
        head.push_str("Content-Type: application/json\r\n");
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: {}\r\n\r\n",
        body.len(),
        if close { "close" } else { "keep-alive" }
    ));
    w.write_all(head.as_bytes())?;
    w.write_all(body)?;
    w.flush()?;
    Ok(())
}

pub fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (percent_decode(k), percent_decode(v)),
            None => (percent_decode(p), String::new()),
        })
        .collect()
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let h = std::str::from_utf8(&b[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                match h {
                    Some(v) => {
                        out.push(v);
                        i += 3;
                    }
                    None => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn percent_encode(s: &str) -> String {
    let mut o = String::new();
    for &c in s.as_bytes() {
        if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~') {
            o.push(c as char);
        } else {
            o.push_str(&format!("%{c:02X}"));
        }
    }
    o
}

pub fn buf_reader<S: Read>(s: S) -> BufReader<S> {
    BufReader::with_capacity(64 * 1024, s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_and_percent() {
        let q = parse_query("sessionId=a%20b&pin=1%2B2&x");
        assert_eq!(q["sessionId"], "a b");
        assert_eq!(q["pin"], "1+2");
        assert_eq!(q["x"], "");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%4"), "%4");
        assert_eq!(percent_decode(&percent_encode("a b/é&")), "a b/é&");
    }

    #[test]
    fn request_and_chunked_body() {
        let raw = b"POST /x?a=1 HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        let mut r = std::io::Cursor::new(&raw[..]);
        let h = read_request(&mut r).unwrap().unwrap();
        assert_eq!(
            (h.method.as_str(), h.path.as_str(), h.query["a"].as_str()),
            ("POST", "/x", "1")
        );
        let b = Body::new(&mut r, &h, false).read_all(100).unwrap();
        assert_eq!(b, b"abcde");
    }

    #[test]
    fn length_body_and_eof() {
        let raw = b"POST / HTTP/1.1\r\nContent-Length: 4\r\n\r\nabcdEXTRA";
        let mut r = std::io::Cursor::new(&raw[..]);
        let h = read_request(&mut r).unwrap().unwrap();
        assert_eq!(Body::new(&mut r, &h, false).read_all(100).unwrap(), b"abcd");
        let mut r = std::io::Cursor::new(&b""[..]);
        assert!(read_request(&mut r).unwrap().is_none());
    }
}
