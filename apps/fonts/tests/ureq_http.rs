//! UreqTransport against a local plain-HTTP server (Range, cuts, 404/500, wrong bytes).

use rosie_fonts::download::fetch_verified;
use rosie_fonts::install::InstallError;
use rosie_fonts::net::{NetError, Transport, UreqTransport};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Ok,
    CutAt(usize),
    Status(u16),
    Wrong,
}

struct Server {
    port: u16,
    mode: Arc<Mutex<Mode>>,
    ranges: Arc<Mutex<Vec<Option<u64>>>>,
}

fn serve(data: Vec<u8>) -> Server {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let mode = Arc::new(Mutex::new(Mode::Ok));
    let ranges = Arc::new(Mutex::new(vec![]));
    let (m, r) = (mode.clone(), ranges.clone());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (m, r, data) = (m.clone(), r.clone(), data.clone());
            std::thread::spawn(move || handle(s, data, *m.lock().unwrap(), r));
        }
    });
    Server { port, mode, ranges }
}

fn handle(mut s: TcpStream, data: Vec<u8>, mode: Mode, ranges: Arc<Mutex<Vec<Option<u64>>>>) {
    let mut rd = BufReader::new(s.try_clone().unwrap());
    let mut from = None;
    let mut line = String::new();
    loop {
        line.clear();
        if rd.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
            from = v.trim().trim_end_matches('-').parse::<u64>().ok();
        }
    }
    ranges.lock().unwrap().push(from);
    if let Mode::Status(c) = mode {
        let _ = write!(
            s,
            "HTTP/1.1 {c} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        return;
    }
    let mut body = data.clone();
    if mode == Mode::Wrong {
        body[5] ^= 0xff;
    }
    let start = from.unwrap_or(0) as usize;
    let part = &body[start.min(body.len())..];
    if from.is_some() {
        let _ = write!(
            s,
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len() - 1,
            body.len(),
            part.len()
        );
    } else {
        let _ = write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            part.len()
        );
    }
    let send = if let Mode::CutAt(n) = mode {
        &part[..n.min(part.len())]
    } else {
        part
    };
    let _ = s.write_all(send);
    let _ = s.flush();
}

fn data() -> Vec<u8> {
    (0..300_000u32)
        .map(|i| (i.wrapping_mul(2654435761) >> 11) as u8)
        .collect()
}

fn sha(d: &[u8]) -> String {
    Sha256::digest(d)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn get_and_range() {
    let d = data();
    let sv = serve(d.clone());
    let t = UreqTransport::new();
    let url = format!("http://127.0.0.1:{}/f", sv.port);
    let mut r = t.get(&url, 0).unwrap();
    assert_eq!(
        (r.status, r.len, r.range_start),
        (200, Some(d.len() as u64), None)
    );
    let mut v = vec![];
    r.body.read_to_end(&mut v).unwrap();
    assert_eq!(v, d);
    let mut r = t.get(&url, 1000).unwrap();
    assert_eq!(
        (r.status, r.range_start, r.len),
        (206, Some(1000), Some(d.len() as u64 - 1000))
    );
    let mut v = vec![];
    r.body.read_to_end(&mut v).unwrap();
    assert_eq!(v, d[1000..]);
}

#[test]
fn http_errors_are_mapped() {
    let sv = serve(vec![1; 10]);
    let t = UreqTransport::new();
    let url = format!("http://127.0.0.1:{}/f", sv.port);
    for c in [404u16, 500, 416] {
        *sv.mode.lock().unwrap() = Mode::Status(c);
        assert!(matches!(t.get(&url, 0), Err(NetError::Http(x)) if x == c));
    }
}

#[test]
fn refused_connection_is_offline() {
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let t = UreqTransport::new();
    assert_eq!(
        t.get(&format!("http://127.0.0.1:{port}/"), 0).err(),
        Some(NetError::Offline)
    );
}

#[test]
fn cut_then_resume_over_real_http() {
    let d = data();
    let sv = serve(d.clone());
    let t = UreqTransport::new();
    let url = format!("http://127.0.0.1:{}/f", sv.port);
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("f.part");
    let cancel = AtomicBool::new(false);
    *sv.mode.lock().unwrap() = Mode::CutAt(100_000);
    let r = fetch_verified(
        &t,
        &url,
        d.len() as u64,
        &sha(&d),
        &part,
        &mut |_| {},
        &cancel,
    );
    assert!(matches!(r, Err(InstallError::Net(_))), "{r:?}");
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 100_000);
    *sv.mode.lock().unwrap() = Mode::Ok;
    fetch_verified(
        &t,
        &url,
        d.len() as u64,
        &sha(&d),
        &part,
        &mut |_| {},
        &cancel,
    )
    .unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), d);
    assert_eq!(*sv.ranges.lock().unwrap(), vec![None, Some(100_000)]);
}

#[test]
fn wrong_bytes_fail_checksum() {
    let d = data();
    let sv = serve(d.clone());
    *sv.mode.lock().unwrap() = Mode::Wrong;
    let t = UreqTransport::new();
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("f.part");
    let r = fetch_verified(
        &t,
        &format!("http://127.0.0.1:{}/f", sv.port),
        d.len() as u64,
        &sha(&d),
        &part,
        &mut |_| {},
        &AtomicBool::new(false),
    );
    assert_eq!(r, Err(InstallError::Checksum { file: "f".into() }));
    assert!(!part.exists());
}
