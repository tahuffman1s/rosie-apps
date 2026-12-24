//! Ask Kiwix for a list and download its smallest file with the app's own code:
//! `fetch <lang> <project> <dir> [stop-after-bytes]`. A check against the real servers, not
//! part of the app. Requests go through `curl`, so that it also works behind a proxy.

use std::io::Read;
use std::process::{Command, Stdio};

use rosie_wiki::net::{NetError, Response, Transport};
use rosie_wiki::worker::{download, editions, Progress};
use rosie_wiki::{catalog, store, zim::Zim};

struct Curl {
    /// Break each connection off after this many bytes.
    cut: Option<u64>,
}

impl Transport for Curl {
    fn get(&self, url: &str, max: usize) -> Result<Vec<u8>, NetError> {
        let out = Command::new("curl")
            .args(["-sSL", "--fail", "--max-filesize", &max.to_string(), url])
            .output()
            .map_err(|e| NetError::Other(e.to_string()))?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(NetError::Http(404))
        }
    }

    fn open(&self, url: &str, from: u64) -> Result<Response, NetError> {
        eprintln!("  GET {url} from {from}");
        let mut cmd = Command::new("curl");
        cmd.args([
            "-sSL",
            "-D",
            "/dev/stderr",
            "-H",
            "Accept-Encoding: identity",
        ]);
        if from > 0 {
            cmd.args(["-r", &format!("{from}-")]);
        }
        let mut child = cmd
            .arg(url)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| NetError::Other(e.to_string()))?;
        // The headers of every hop arrive before the body; read them up to the last blank line.
        let mut err = child.stderr.take().unwrap();
        let (mut head, mut b) = (String::new(), [0u8; 1]);
        let (mut status, mut len, mut start) = (0u16, None, None);
        loop {
            if err.read(&mut b).unwrap_or(0) == 0 {
                break;
            }
            head.push(b[0] as char);
            if head.ends_with("\r\n\r\n") {
                if head.contains("Connection Established") {
                    // The proxy's answer to CONNECT, not the server's.
                    head.clear();
                    continue;
                }
                let mut lines = head.lines();
                status = lines
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let mut next = false;
                for l in lines {
                    let low = l.to_ascii_lowercase();
                    if let Some(v) = low.strip_prefix("content-length:") {
                        len = v.trim().parse().ok();
                    } else if let Some(v) = low.strip_prefix("content-range: bytes ") {
                        start = v.split('-').next().and_then(|s| s.parse().ok());
                    } else if low.starts_with("location:") {
                        next = true;
                    }
                }
                head.clear();
                if !next {
                    break;
                }
                // A hop that leads nowhere leaves this as the answer.
                status = 502;
            }
        }
        if status == 0 {
            return Err(NetError::Offline);
        }
        if !(status == 200 || status == 206 || status == 416) {
            return Err(NetError::Http(status));
        }
        let body = child.stdout.take().unwrap();
        let body: Box<dyn Read + Send> = match self.cut {
            Some(n) => Box::new(Cut {
                inner: body,
                left: n,
            }),
            None => Box::new(body),
        };
        Ok(Response {
            status,
            len,
            range_start: start,
            body,
        })
    }

    fn pause(&self) {}
}

struct Cut<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for Cut<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionReset,
                "connection reset",
            ));
        }
        let n = (buf.len() as u64).min(self.left) as usize;
        let n = self.inner.read(&mut buf[..n])?;
        self.left -= n as u64;
        Ok(n)
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (lang, project, dir) = (
        a.get(1).map_or("eng", |s| s),
        a.get(2).map_or("wikipedia", |s| s),
        a.get(3).map_or(".", |s| s),
    );
    let t = Curl {
        cut: a.get(4).and_then(|s| s.parse().ok()),
    };
    let mut list = editions(&t, lang, project).expect("the list");
    catalog::sort(&mut list);
    println!(
        "{} editions, {} too large",
        list.len(),
        list.iter().filter(|e| !e.fits_storage()).count()
    );
    for e in list.iter().take(6) {
        println!("  {}  |  {}  |  {}", e.title, e.facts(), e.file_name());
    }
    let Some(e) = list.first() else { return };
    let p = Progress::default();
    let path = download(
        &t,
        e,
        std::path::Path::new(dir),
        store::MAX_FILE,
        &|d| store::free_space(d).unwrap_or(u64::MAX),
        &p,
    )
    .expect("the download");
    let z = Zim::open(&path).expect("a ZIM file");
    println!(
        "{} ({} bytes, listed as {}): {:?}, {:?} articles, main page {:?}",
        path.display(),
        p.got(),
        e.size,
        z.metadata("Title"),
        z.article_count(),
        z.main_page().map(|e| e.title)
    );
}
