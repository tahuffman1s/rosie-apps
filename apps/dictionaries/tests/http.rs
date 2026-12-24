//! The real `UreqTransport` against a tiny HTTP/1.1 server on 127.0.0.1, plus
//! (ignored) real HTTPS requests to check certificate validation.

use rosie_dictionaries::download::{fetch_verified, free_space, sha256_file, DownloadError};
use rosie_dictionaries::net::{NetError, Transport, UreqTransport};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn data(n: usize) -> Vec<u8> {
    let mut x: u32 = 0x9e37_79b9;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

fn sha_hex(d: &[u8]) -> String {
    Sha256::digest(d)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct Server {
    port: u16,
    /// Requests seen for /drop.
    drops: Arc<AtomicUsize>,
}

impl Server {
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }
}

fn read_request(s: &mut TcpStream) -> Option<(String, Option<u64>)> {
    let mut buf = Vec::new();
    let mut b = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        if s.read(&mut b).ok()? == 0 {
            return None;
        }
        buf.push(b[0]);
    }
    let text = String::from_utf8_lossy(&buf).to_string();
    let path = text.lines().next()?.split_whitespace().nth(1)?.to_string();
    let from = text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        if !k.eq_ignore_ascii_case("range") {
            return None;
        }
        v.trim()
            .strip_prefix("bytes=")?
            .trim_end_matches('-')
            .parse()
            .ok()
    });
    Some((path, from))
}

fn serve(body: Vec<u8>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let drops = Arc::new(AtomicUsize::new(0));
    let d2 = drops.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut s) = conn else { continue };
            let body = body.clone();
            let drops = d2.clone();
            std::thread::spawn(move || {
                let Some((path, from)) = read_request(&mut s) else {
                    return;
                };
                match path.as_str() {
                    "/missing" => {
                        let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                    "/stall" => std::thread::sleep(Duration::from_secs(3)),
                    "/redirect-http" => {
                        let _ = s.write_all(
                            b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                    "/file" | "/drop" => {
                        let first_drop =
                            path == "/drop" && drops.fetch_add(1, Ordering::SeqCst) == 0;
                        let start = from.unwrap_or(0) as usize;
                        if start >= body.len() {
                            let _ = s.write_all(b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                            return;
                        }
                        let part = &body[start..];
                        let head = if from.is_some() {
                            format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                start,
                                body.len() - 1,
                                body.len(),
                                part.len()
                            )
                        } else {
                            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", part.len())
                        };
                        let _ = s.write_all(head.as_bytes());
                        let send = if first_drop {
                            part.len() / 2
                        } else {
                            part.len()
                        };
                        let _ = s.write_all(&part[..send]);
                        let _ = s.flush();
                    }
                    _ => {
                        let _ = s.write_all(
                            b"HTTP/1.1 500 Oops\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                }
            });
        }
    });
    Server { port, drops }
}

fn read_all(r: rosie_dictionaries::net::Response) -> std::io::Result<Vec<u8>> {
    let mut v = Vec::new();
    let mut b = r.body;
    b.read_to_end(&mut v)?;
    Ok(v)
}

#[test]
fn get_200_body() {
    let d = data(100_000);
    let s = serve(d.clone());
    let t = UreqTransport::new().allow_http();
    let r = t.get(&s.url("/file"), 0).unwrap();
    assert_eq!((r.status, r.len, r.range_start), (200, Some(100_000), None));
    assert_eq!(read_all(r).unwrap(), d);
}

#[test]
fn range_gives_206() {
    let d = data(100_000);
    let s = serve(d.clone());
    let t = UreqTransport::new().allow_http();
    let r = t.get(&s.url("/file"), 40_000).unwrap();
    assert_eq!(
        (r.status, r.len, r.range_start),
        (206, Some(60_000), Some(40_000))
    );
    assert_eq!(read_all(r).unwrap(), d[40_000..]);
    let r = t.get(&s.url("/file"), 100_000).unwrap();
    assert_eq!(r.status, 416);
}

#[test]
fn not_found_is_a_response() {
    let s = serve(vec![]);
    let t = UreqTransport::new().allow_http();
    assert_eq!(t.get(&s.url("/missing"), 0).unwrap().status, 404);
    assert_eq!(t.get(&s.url("/other"), 0).unwrap().status, 500);
}

#[test]
fn stalled_server_times_out() {
    let s = serve(vec![]);
    let t = UreqTransport::with_timeouts(Duration::from_secs(2), Duration::from_millis(300))
        .allow_http();
    let started = std::time::Instant::now();
    assert!(matches!(t.get(&s.url("/stall"), 0), Err(NetError::Timeout)));
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn connection_refused_is_offline() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let t = UreqTransport::new().allow_http();
    assert!(matches!(
        t.get(&format!("http://127.0.0.1:{port}/x"), 0),
        Err(NetError::Offline)
    ));
}

#[test]
fn https_only_without_allow_http() {
    let s = serve(vec![1, 2, 3]);
    let t = UreqTransport::new();
    assert!(matches!(t.get(&s.url("/file"), 0), Err(NetError::Insecure)));
}

#[test]
fn redirect_is_followed_and_failure_reported() {
    // ureq's https_only is checked on every hop (so an https -> http redirect gives
    // NetError::Insecure); that cannot be shown offline with a plain-http test server.
    // Here (allow_http) the redirect target is dead, so the hop must fail, not hang.
    let s = serve(vec![]);
    let t = UreqTransport::new().allow_http();
    assert!(t.get(&s.url("/redirect-http"), 0).is_err());
}

#[test]
fn fetch_verified_through_a_dropped_connection() {
    let d = data(500_000);
    let s = serve(d.clone());
    let t = UreqTransport::new().allow_http();
    let dir = tempfile_dir();
    let dest = dir.join("dict.bin");
    let urls = [s.url("/drop")];
    let sha = sha_hex(&d);
    let free = |p: &Path| free_space(p);
    let cancel = AtomicBool::new(false);

    let e = fetch_verified(
        &t,
        &urls,
        500_000,
        &sha,
        &dest,
        0,
        &free,
        &mut |_| {},
        &cancel,
    )
    .unwrap_err();
    assert!(matches!(e, DownloadError::Net(_)), "{e:?}");
    let part = dir.join("dict.bin.part");
    let have = std::fs::metadata(&part).unwrap().len();
    assert!(have > 0 && have < 500_000, "{have}");
    assert!(!dest.exists());

    fetch_verified(
        &t,
        &urls,
        500_000,
        &sha,
        &dest,
        0,
        &free,
        &mut |_| {},
        &cancel,
    )
    .unwrap();
    assert_eq!(s.drops.load(Ordering::SeqCst), 2);
    assert_eq!(std::fs::read(&dest).unwrap(), d);
    assert_eq!(sha256_file(&dest).unwrap(), sha);
    assert!(!part.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

fn tempfile_dir() -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!(
        "rosie-dict-http-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn real(url: &str, size: u64, expect: Option<&str>) {
    let t = UreqTransport::new();
    let dir = tempfile_dir();
    let dest = dir.join("f");
    let sha = expect.map(str::to_string).unwrap_or_default();
    let mut urls = vec![url.to_string()];
    urls.truncate(1);
    let r = fetch_verified(
        &t,
        &urls,
        size,
        &sha,
        &dest,
        0,
        &|p| free_space(p),
        &mut |_| {},
        &AtomicBool::new(false),
    );
    match expect {
        // Unknown checksum: expect a mismatch and print the real one from the part-less download.
        None => {
            assert_eq!(
                r,
                Err(DownloadError::Checksum),
                "download failed before the checksum: {r:?}"
            );
            let resp = t.get(url, 0).expect("GET");
            assert_eq!(resp.status, 200);
            let bytes = read_all(resp).unwrap();
            assert_eq!(bytes.len() as u64, size);
            println!("sha256 of {url}: {}", sha_hex(&bytes));
        }
        Some(_) => r.unwrap(),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "needs internet"]
fn real_https_freedict() {
    real(
        "https://download.freedict.org/dictionaries/eng-swe/2026.12.07/freedict-eng-swe-2026.12.07.stardict.tar.xz",
        2_101_872,
        None,
    );
}

#[test]
#[ignore = "needs internet"]
fn real_https_debian() {
    real(
        "https://deb.debian.org/debian/pool/main/d/dict-devil/dict-devil_1.0-13.1_all.deb",
        179_760,
        Some("6a535684def2a1f70cd42da16d12d43f0e9dc3e54e4a329178eebab3170e3154"),
    );
}
