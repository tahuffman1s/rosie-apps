//! Logging in with a phone: the reader serves a small login page on the local network,
//! and shows its address as a QR code. A phone on the same Wi-Fi scans it, its own keyboard
//! types the name and password, and the reader logs in with them (the password goes no
//! further than the reader, and is not kept).
//!
//! The page's address holds a secret made afresh each time, so only who sees the screen
//! can reach it, and it is served only while the login shows. It is plain HTTP inside the
//! local network: the password crosses the Wi-Fi once, to the reader.

use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

use crate::retro::Login;

/// The ports tried, in turn.
const PORTS: [u16; 4] = [8765, 8766, 8767, 8768];
const MAX_HEAD: usize = 16 << 10;
const MAX_BODY: usize = 4 << 10;

/// Logging in with a name and password: the login, or why not.
pub type LogIn = Box<dyn Fn(&str, &str) -> Result<Login, String> + Send>;

/// The page being served; it stops when dropped.
pub struct Server {
    pub url: String,
    stop: Arc<AtomicBool>,
    /// A login made from the phone.
    pub rx: Receiver<Login>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The reader's address on the local network, if it has one.
pub fn local_ip() -> Option<IpAddr> {
    // A UDP socket "connected" outwards sends nothing, but says which address would go.
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:80").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// A secret for the page's address: random where the system has it.
fn secret() -> String {
    let mut b = [0u8; 9];
    let ok = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_ok();
    if !ok {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        b = crate::retro::md5(format!("{t:?}{:?}", std::thread::current().id()).as_bytes())[..9]
            .try_into()
            .unwrap();
    }
    const ABC: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
    b.iter()
        .map(|v| ABC[*v as usize % ABC.len()] as char)
        .collect()
}

/// Serve the login page at `ip`, logging in with `log_in`.
pub fn start(ip: IpAddr, log_in: LogIn) -> std::io::Result<Server> {
    let mut last = None;
    let listener = PORTS
        .iter()
        .find_map(|p| match TcpListener::bind((ip, *p)) {
            Ok(l) => Some(l),
            Err(e) => {
                last = Some(e);
                None
            }
        });
    let listener = listener.ok_or_else(|| last.unwrap())?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let token = secret();
    let url = format!("http://{ip}:{port}/{token}");
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = channel();
    let flag = stop.clone();
    std::thread::Builder::new()
        .name("inkboy-phone".into())
        .spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if let Some(login) = serve(stream, &token, &log_in) {
                            if tx.send(login).is_err() {
                                return;
                            }
                        }
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        })?;
    Ok(Server { url, stop, rx })
}

/// `%XX` and `+` of a form field undone.
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("x"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn field(form: &str, name: &str) -> String {
    form.split('&')
        .find_map(|kv| {
            kv.split_once('=')
                .filter(|(k, _)| *k == name)
                .map(|(_, v)| decode(v))
        })
        .unwrap_or_default()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The page: a form, a note over it, or the end.
fn page(note: Option<&str>, done: bool) -> String {
    let body = if done {
        format!(
            "<p class=ok>{}</p><p>You can close this page.</p>",
            html_escape(note.unwrap_or(""))
        )
    } else {
        format!(
            "{}<form method=post><label>Name<input name=u autocapitalize=off autocorrect=off autocomplete=username required></label>\
             <label>Password<input name=p type=password autocomplete=current-password required></label>\
             <button>Log in</button></form>",
            note.map_or(String::new(), |n| format!("<p class=no>{}</p>", html_escape(n)))
        )
    };
    format!(
        "<!DOCTYPE html><html><head><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>\
         <title>Inkboy: RetroAchievements</title><style>\
         body{{font:18px system-ui,sans-serif;max-width:26em;margin:2em auto;padding:0 1em;color:#111;background:#fff}}\
         h1{{font-size:1.3em;border-bottom:3px solid #111;padding-bottom:.3em}}\
         label{{display:block;margin:1em 0}}input{{display:block;width:100%;box-sizing:border-box;font:inherit;padding:.6em;border:2px solid #111;border-radius:0;margin-top:.3em}}\
         button{{font:inherit;font-weight:bold;width:100%;padding:.8em;background:#111;color:#fff;border:0}}\
         .no{{border:2px solid #111;padding:.6em}}.ok{{font-weight:bold}}</style></head>\
         <body><h1>INKBOY &middot; RetroAchievements</h1>{body}\
         <p><small>The name and password go to your reader, which logs in with them. The password is not kept.</small></p></body></html>"
    )
}

fn reply(mut s: TcpStream, status: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body.as_bytes());
}

/// One request: the page, or a login from it.
fn serve(mut s: TcpStream, token: &str, log_in: &LogIn) -> Option<Login> {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > MAX_HEAD {
            return None;
        }
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut first = head.lines().next().unwrap_or("").split(' ');
    let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    if path.split('?').next() != Some(&format!("/{token}")) {
        reply(s, "404 Not Found", "<!DOCTYPE html><p>Not here.</p>");
        return None;
    }
    match method {
        "GET" => {
            reply(s, "200 OK", &page(None, false));
            None
        }
        "POST" => {
            let len = head
                .lines()
                .find_map(|l| {
                    l.split_once(':')
                        .filter(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
                })
                .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                .unwrap_or(0)
                .min(MAX_BODY);
            let mut body = buf[head_end..].to_vec();
            while body.len() < len {
                match s.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => body.extend_from_slice(&chunk[..n]),
                }
            }
            body.truncate(len);
            let form = String::from_utf8_lossy(&body).into_owned();
            let (user, pass) = (field(&form, "u"), field(&form, "p"));
            if user.trim().is_empty() || pass.is_empty() {
                reply(
                    s,
                    "200 OK",
                    &page(Some("Type your name and password."), false),
                );
                return None;
            }
            match log_in(user.trim(), &pass) {
                Ok(l) => {
                    reply(
                        s,
                        "200 OK",
                        &page(Some(&format!("Logged in as {}.", l.user)), true),
                    );
                    Some(l)
                }
                Err(why) => {
                    reply(s, "200 OK", &page(Some(&why), false));
                    None
                }
            }
        }
        _ => {
            reply(s, "405 Method Not Allowed", "<!DOCTYPE html><p>No.</p>");
            None
        }
    }
}

/// The QR code of a text: its dots (dark `true`), a row at a time, and how many a row.
pub fn qr(text: &str) -> Option<(Vec<bool>, usize)> {
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M).ok()?;
    let w = code.width();
    Some((
        code.to_colors()
            .iter()
            .map(|c| *c == qrcode::Color::Dark)
            .collect(),
        w,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(addr: &str, req: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn a_phone_logs_in_through_the_page() {
        let log_in: LogIn = Box::new(|u, p| {
            if p == "right pass" {
                Ok(Login {
                    user: u.to_string(),
                    token: "tok".into(),
                })
            } else {
                Err("Invalid user/password combination.".into())
            }
        });
        let server = start("127.0.0.1".parse().unwrap(), log_in).unwrap();
        let rest = server.url.strip_prefix("http://").unwrap();
        let (addr, path) = rest.split_once('/').unwrap();
        let path = format!("/{path}");
        // Without the secret: nothing.
        assert!(ask(addr, "GET / HTTP/1.1\r\nHost: x\r\n\r\n").starts_with("HTTP/1.1 404"));
        let get = ask(addr, &format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n"));
        assert!(get.starts_with("HTTP/1.1 200") && get.contains("type=password"));
        let post = |body: &str| {
            ask(addr, &format!("POST {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
        };
        let wrong = post("u=Player&p=nope");
        assert!(wrong.contains("Invalid user/password"));
        assert!(server.rx.try_recv().is_err());
        let ok = post("u=Pl%40yer+1&p=right+pass");
        assert!(ok.contains("Logged in as Pl@yer 1."), "{ok}");
        let l = server.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(l.user, "Pl@yer 1");
    }

    #[test]
    fn the_address_makes_a_qr_code() {
        let (dots, w) = qr("http://192.168.1.23:8765/abcdefghj").unwrap();
        assert_eq!(dots.len(), w * w);
        assert!(w >= 21 && dots[0], "a finder pattern in the corner");
        assert_eq!(decode("a%20b+c%2"), "a b c%2");
    }
}
