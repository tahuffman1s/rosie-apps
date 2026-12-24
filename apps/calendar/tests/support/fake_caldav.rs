//! In-process fake CalDAV server for tests: std `TcpListener` on 127.0.0.1:0, one
//! thread per connection, minimal HTTP/1.1 (Content-Length bodies, `Connection: close`).
//!
//! Layout: `/.well-known/caldav` redirects to the principal
//! `/dav/principals/alice/`, whose calendar-home-set is `/dav/calendars/alice/` with the
//! calendars `personal` (writable, the one with events), `work` (read-only) and a
//! non-calendar `inbox`. Credentials: `alice` / `secret`.
#![allow(dead_code)]

use rosie_calendar::caldav::util::{parse_utc, pct_decode};
use rosie_calendar::caldav::xml::xml_escape;
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const USER: &str = "alice";
pub const PASS: &str = "secret";
pub const PRINCIPAL: &str = "/dav/principals/alice/";
pub const HOME: &str = "/dav/calendars/alice/";
pub const CAL: &str = "/dav/calendars/alice/personal/";
pub const WORK: &str = "/dav/calendars/alice/work/";
pub const INBOX: &str = "/dav/calendars/alice/inbox/";

/// A scripted failure for the next matching request.
#[derive(Clone, Debug)]
pub enum Failure {
    /// Answer with this status (and optional Retry-After seconds).
    Status(u16, Option<u64>),
    /// Close the connection without answering.
    Close,
    /// Hold the connection for this many milliseconds without answering, then close it.
    Stall(u64),
}

#[derive(Clone, Debug)]
pub struct Logged {
    pub method: String,
    pub path: String,
    pub depth: Option<String>,
    pub has_auth: bool,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    /// The report kind for REPORT (`calendar-query`, `calendar-multiget`, `sync-collection`).
    pub report: Option<String>,
}

struct Res {
    ics: String,
    etag: String,
}

struct St {
    res: BTreeMap<String, Res>,
    rev: u64,
    changes: Vec<(u64, String)>,
    epoch: u32,
    etag_counter: u64,
    sync_enabled: bool,
    wellknown: bool,
    plain_web: bool,
    redirect_to: Option<String>,
    multiget_max: Option<usize>,
    put_missing_is_404: bool,
    put_no_etag: bool,
    log: Vec<Logged>,
    fail: VecDeque<(String, Failure)>,
}

pub struct Fake {
    pub addr: SocketAddr,
    st: Arc<Mutex<St>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// A one-event iCalendar document.
pub fn ics(uid: &str, summary: &str, dtstart: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//fake//EN\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20261201T000000Z\r\nDTSTART:{dtstart}\r\nDTEND:{dtstart}\r\nSUMMARY:{summary}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

impl Fake {
    pub fn start() -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().expect("addr");
        let st = Arc::new(Mutex::new(St {
            res: BTreeMap::new(),
            rev: 0,
            changes: vec![],
            epoch: 1,
            etag_counter: 0,
            sync_enabled: true,
            wellknown: true,
            plain_web: false,
            redirect_to: None,
            multiget_max: None,
            put_missing_is_404: false,
            put_no_etag: false,
            log: vec![],
            fail: VecDeque::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (st2, stop2) = (st.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((s, _)) => {
                        let st = st2.clone();
                        std::thread::spawn(move || {
                            let _ = s.set_nonblocking(false);
                            // Stress knob: FAKE_CALDAV_DELAY_MS slows every reply, to check
                            // that tests wait for background work instead of racing it.
                            if let Some(ms) = std::env::var("FAKE_CALDAV_DELAY_MS")
                                .ok()
                                .and_then(|v| v.parse::<u64>().ok())
                            {
                                std::thread::sleep(Duration::from_millis(ms));
                            }
                            let _ = handle(s, st);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(3)),
                }
            }
        });
        Fake { addr, st, stop }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn base(&self) -> String {
        format!("http://{}", self.addr)
    }
    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.base(), path)
    }
    pub fn cal_url(&self) -> String {
        self.url(CAL)
    }

    // ---- server-side data changes (as another client would make them)

    pub fn put_event(&self, uid: &str, summary: &str, dtstart: &str) -> String {
        let path = format!("{CAL}{uid}.ics");
        self.put_raw(&path, &ics(uid, summary, dtstart));
        path
    }
    pub fn put_raw(&self, path: &str, text: &str) {
        let mut s = self.lock();
        store(&mut s, path, text);
    }
    pub fn edit_event(&self, uid: &str, summary: &str) {
        let mut s = self.lock();
        let found = s
            .res
            .iter()
            .find(|(_, r)| r.ics.contains(&format!("UID:{uid}\r\n")))
            .map(|(p, r)| (p.clone(), r.ics.clone()));
        if let Some((p, text)) = found {
            let new: Vec<String> = text
                .split("\r\n")
                .map(|l| {
                    if l.starts_with("SUMMARY:") {
                        format!("SUMMARY:{summary}")
                    } else {
                        l.to_string()
                    }
                })
                .collect();
            store(&mut s, &p, &new.join("\r\n"));
        }
    }
    pub fn remove_event(&self, uid: &str) {
        let mut s = self.lock();
        let found = s
            .res
            .iter()
            .find(|(_, r)| r.ics.contains(&format!("UID:{uid}\r\n")))
            .map(|(p, _)| p.clone());
        if let Some(p) = found {
            s.res.remove(&p);
            s.rev += 1;
            let rev = s.rev;
            s.changes.push((rev, p));
        }
    }
    pub fn path_of(&self, uid: &str) -> Option<String> {
        self.lock()
            .res
            .iter()
            .find(|(_, r)| r.ics.contains(&format!("UID:{uid}\r\n")))
            .map(|(p, _)| p.clone())
    }
    pub fn has(&self, uid: &str) -> bool {
        self.path_of(uid).is_some()
    }
    pub fn raw(&self, path: &str) -> Option<String> {
        self.lock().res.get(path).map(|r| r.ics.clone())
    }
    pub fn summary_of(&self, uid: &str) -> Option<String> {
        let p = self.path_of(uid)?;
        let t = self.raw(&p)?;
        t.lines()
            .find_map(|l| l.strip_prefix("SUMMARY:").map(str::to_string))
    }
    pub fn etag_of(&self, path: &str) -> Option<String> {
        self.lock().res.get(path).map(|r| r.etag.clone())
    }
    pub fn resource_count(&self) -> usize {
        self.lock().res.len()
    }

    // ---- behaviour switches

    pub fn set_sync_enabled(&self, on: bool) {
        self.lock().sync_enabled = on;
    }
    /// Every previously issued sync-token becomes invalid.
    pub fn invalidate_tokens(&self) {
        self.lock().epoch += 1;
    }
    pub fn set_multiget_max(&self, n: Option<usize>) {
        self.lock().multiget_max = n;
    }
    pub fn fail_next(&self, method: &str, f: Failure) {
        self.lock().fail.push_back((method.to_string(), f));
    }
    pub fn set_plain_web(&self, on: bool) {
        self.lock().plain_web = on;
    }
    pub fn set_wellknown(&self, on: bool) {
        self.lock().wellknown = on;
    }
    pub fn redirect_wellknown_to(&self, absolute: &str) {
        self.lock().redirect_to = Some(absolute.to_string());
    }
    pub fn set_put_missing_is_404(&self, on: bool) {
        self.lock().put_missing_is_404 = on;
    }
    pub fn set_put_no_etag(&self, on: bool) {
        self.lock().put_no_etag = on;
    }

    // ---- request log

    pub fn log(&self) -> Vec<Logged> {
        self.lock().log.clone()
    }
    pub fn clear_log(&self) {
        self.lock().log.clear();
    }
    pub fn count(&self, method: &str) -> usize {
        self.lock()
            .log
            .iter()
            .filter(|l| l.method == method)
            .count()
    }
    pub fn count_report(&self, kind: &str) -> usize {
        self.lock()
            .log
            .iter()
            .filter(|l| l.report.as_deref() == Some(kind))
            .count()
    }
}

fn store(s: &mut St, path: &str, text: &str) -> String {
    s.etag_counter += 1;
    let etag = format!("\"e{}\"", s.etag_counter);
    s.res.insert(
        path.to_string(),
        Res {
            ics: text.to_string(),
            etag: etag.clone(),
        },
    );
    s.rev += 1;
    let rev = s.rev;
    s.changes.push((rev, path.to_string()));
    etag
}

struct Request {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: String,
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

fn reply(status: u16, body: &str) -> Reply {
    Reply {
        status,
        headers: vec![("Content-Type".into(), "text/plain".into())],
        body: body.to_string(),
    }
}

fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut rd = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    rd.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let path = target.split('?').next().unwrap_or("").to_string();
    let mut headers = BTreeMap::new();
    loop {
        let mut h = String::new();
        if rd.read_line(&mut h).ok()? == 0 {
            return None;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    rd.read_exact(&mut body).ok()?;
    Some(Request {
        method,
        path,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

fn handle(mut stream: TcpStream, st: Arc<Mutex<St>>) -> Option<()> {
    let req = read_request(&mut stream)?;
    let rep = {
        let mut s = st.lock().unwrap_or_else(|e| e.into_inner());
        let report = if req.method == "REPORT" {
            report_kind(&req.body)
        } else {
            None
        };
        s.log.push(Logged {
            method: req.method.clone(),
            path: req.path.clone(),
            depth: req.headers.get("depth").cloned(),
            has_auth: req.headers.contains_key("authorization"),
            headers: req.headers.clone(),
            body: req.body.clone(),
            report,
        });
        let pos = s
            .fail
            .iter()
            .position(|(m, _)| m == "*" || *m == req.method);
        if let Some(i) = pos {
            match s.fail.remove(i).map(|x| x.1) {
                Some(Failure::Close) => return None,
                Some(Failure::Stall(ms)) => {
                    drop(s);
                    std::thread::sleep(Duration::from_millis(ms));
                    return None;
                }
                Some(Failure::Status(code, ra)) => {
                    let mut r = reply(code, "injected failure");
                    if let Some(ra) = ra {
                        r.headers.push(("Retry-After".into(), ra.to_string()));
                    }
                    drop(s);
                    return write_reply(&mut stream, r, true);
                }
                None => {}
            }
        }
        route(&mut s, &req)
    };
    let dav = !st.lock().unwrap_or_else(|e| e.into_inner()).plain_web;
    write_reply(&mut stream, rep, dav)
}

fn write_reply(stream: &mut TcpStream, r: Reply, dav: bool) -> Option<()> {
    let mut out = format!(
        "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n",
        r.status,
        r.body.len()
    );
    if dav {
        out.push_str("DAV: 1, calendar-access\r\n");
    }
    for (k, v) in &r.headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    stream.write_all(out.as_bytes()).ok()?;
    stream.write_all(r.body.as_bytes()).ok()?;
    stream.flush().ok()
}

fn report_kind(body: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(body).ok()?;
    Some(doc.root_element().tag_name().name().to_string())
}

fn trim(p: &str) -> &str {
    let t = p.trim_end_matches('/');
    if t.is_empty() {
        "/"
    } else {
        t
    }
}

fn check_auth(req: &Request) -> bool {
    use base64::Engine;
    let want = base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{PASS}"));
    req.headers
        .get("authorization")
        .map(|a| a == &format!("Basic {want}"))
        .unwrap_or(false)
}

fn route(s: &mut St, req: &Request) -> Reply {
    if s.plain_web {
        return Reply {
            status: 200,
            headers: vec![("Content-Type".into(), "text/html".into())],
            body: "<html>hello</html>".into(),
        };
    }
    if req.path == "/.well-known/caldav" {
        if !s.wellknown {
            return reply(404, "no");
        }
        let loc = s
            .redirect_to
            .clone()
            .unwrap_or_else(|| PRINCIPAL.to_string());
        return Reply {
            status: 301,
            headers: vec![("Location".into(), loc)],
            body: String::new(),
        };
    }
    if !check_auth(req) {
        return Reply {
            status: 401,
            headers: vec![("WWW-Authenticate".into(), "Basic realm=\"fake\"".into())],
            body: "auth".into(),
        };
    }
    match req.method.as_str() {
        "PROPFIND" => propfind(s, req),
        "REPORT" => report(s, req),
        "PUT" => put(s, req),
        "DELETE" => delete(s, req),
        "GET" => match s.res.get(&req.path) {
            Some(r) => Reply {
                status: 200,
                headers: vec![("ETag".into(), r.etag.clone())],
                body: r.ics.clone(),
            },
            None => reply(404, "missing"),
        },
        _ => reply(405, "method"),
    }
}

// ------------------------------------------------------------ PROPFIND

fn requested_props(body: &str) -> Vec<String> {
    let Ok(doc) = roxmltree::Document::parse(body) else {
        return vec![];
    };
    doc.descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "prop")
        .map(|p| {
            p.children()
                .filter(|c| c.is_element())
                .map(|c| c.tag_name().name().to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn ctag(s: &St) -> String {
    format!("ctag-{}", s.rev)
}

fn token(s: &St) -> String {
    format!("urn:fake:sync:{}:{}", s.epoch, s.rev)
}

fn prop_value(s: &St, path: &str, name: &str) -> Option<String> {
    let p = trim(path);
    let is_cal = p == trim(CAL) || p == trim(WORK);
    match name {
        "current-user-principal" if p == "/" || p == "/dav" || p == trim(PRINCIPAL) => {
            Some(format!("<D:current-user-principal><D:href>{PRINCIPAL}</D:href></D:current-user-principal>"))
        }
        "calendar-home-set" if p == trim(PRINCIPAL) => Some(format!("<C:calendar-home-set><D:href>{HOME}</D:href></C:calendar-home-set>")),
        "displayname" => match p {
            x if x == trim(PRINCIPAL) => Some("<D:displayname>Alice</D:displayname>".into()),
            x if x == trim(HOME) => Some("<D:displayname>Home</D:displayname>".into()),
            x if x == trim(CAL) => Some("<D:displayname>Personal &amp; Co</D:displayname>".into()),
            x if x == trim(WORK) => Some("<D:displayname>Work</D:displayname>".into()),
            _ => None,
        },
        "resourcetype" => {
            if p == trim(PRINCIPAL) {
                Some("<D:resourcetype><D:collection/><D:principal/></D:resourcetype>".into())
            } else if is_cal {
                Some("<D:resourcetype><D:collection/><C:calendar/></D:resourcetype>".into())
            } else if p == trim(HOME) {
                Some("<D:resourcetype><D:collection/></D:resourcetype>".into())
            } else if p == trim(INBOX) {
                Some("<D:resourcetype><D:collection/><C:schedule-inbox/></D:resourcetype>".into())
            } else {
                None
            }
        }
        "calendar-color" if is_cal => Some("<A:calendar-color>#112233FF</A:calendar-color>".into()),
        "getctag" if p == trim(CAL) => Some(format!("<CS:getctag>{}</CS:getctag>", ctag(s))),
        "sync-token" if p == trim(CAL) && s.sync_enabled => Some(format!("<D:sync-token>{}</D:sync-token>", token(s))),
        "supported-calendar-component-set" if is_cal => {
            Some("<C:supported-calendar-component-set><C:comp name=\"VEVENT\"/></C:supported-calendar-component-set>".into())
        }
        "current-user-privilege-set" if is_cal => {
            if p == trim(WORK) {
                Some("<D:current-user-privilege-set><D:privilege><D:read/></D:privilege></D:current-user-privilege-set>".into())
            } else {
                Some("<D:current-user-privilege-set><D:privilege><D:read/></D:privilege><D:privilege><D:write/></D:privilege></D:current-user-privilege-set>".into())
            }
        }
        "getetag" => s.res.get(path).map(|r| format!("<D:getetag>{}</D:getetag>", r.etag)),
        _ => None,
    }
}

fn response_xml(s: &St, path: &str, props: &[String]) -> String {
    let (mut ok, mut missing) = (String::new(), String::new());
    for n in props {
        match prop_value(s, path, n) {
            Some(v) => ok.push_str(&v),
            None => missing.push_str(&format!("<D:{n}/>")),
        }
    }
    let mut x = format!("<D:response><D:href>{}</D:href>", xml_escape(path));
    if !ok.is_empty() {
        x.push_str(&format!(
            "<D:propstat><D:prop>{ok}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>"
        ));
    }
    if !missing.is_empty() {
        x.push_str(&format!("<D:propstat><D:prop>{missing}</D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat>"));
    }
    x.push_str("</D:response>");
    x
}

const MS_OPEN: &str = "<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\" xmlns:A=\"http://apple.com/ns/ical/\" xmlns:CS=\"http://calendarserver.org/ns/\">";

fn multistatus(body: String) -> Reply {
    Reply {
        status: 207,
        headers: vec![("Content-Type".into(), "application/xml".into())],
        body: format!("{MS_OPEN}{body}</D:multistatus>"),
    }
}

fn propfind(s: &St, req: &Request) -> Reply {
    let p = trim(&req.path);
    let known = [
        "/",
        "/dav",
        trim(PRINCIPAL),
        trim(HOME),
        trim(CAL),
        trim(WORK),
        trim(INBOX),
    ];
    let is_res = s.res.contains_key(&req.path);
    if !known.contains(&p) && !is_res {
        return reply(404, "no such resource");
    }
    let props = requested_props(&req.body);
    let depth = req.headers.get("depth").map(String::as_str).unwrap_or("0");
    let mut out = response_xml(s, &req.path, &props);
    if depth == "1" {
        if p == trim(HOME) {
            for c in [CAL, WORK, INBOX] {
                out.push_str(&response_xml(s, c, &props));
            }
        } else if p == trim(CAL) {
            for path in s.res.keys() {
                out.push_str(&response_xml(s, path, &props));
            }
        }
    }
    multistatus(out)
}

// ------------------------------------------------------------ REPORT

fn in_cal(path: &str) -> bool {
    path.starts_with(CAL) && !path.ends_with('/')
}

fn dtstart_of(text: &str) -> Option<i64> {
    let ev = text.split("BEGIN:VEVENT").nth(1)?; // not the DTSTART of a VTIMEZONE
    let l = ev.lines().find(|l| l.starts_with("DTSTART"))?;
    parse_utc(l.rsplit(':').next()?)
}

fn report(s: &St, req: &Request) -> Reply {
    if trim(&req.path) == trim(WORK) {
        return multistatus(String::new()); // the read-only calendar is always empty
    }
    if trim(&req.path) != trim(CAL) {
        return reply(404, "no such collection");
    }
    let Ok(doc) = roxmltree::Document::parse(&req.body) else {
        return reply(400, "bad xml");
    };
    let root = doc.root_element();
    match root.tag_name().name() {
        "calendar-query" => {
            let range = root
                .descendants()
                .find(|n| n.tag_name().name() == "time-range")
                .map(|n| {
                    (
                        n.attribute("start").and_then(parse_utc).unwrap_or(i64::MIN),
                        n.attribute("end").and_then(parse_utc).unwrap_or(i64::MAX),
                    )
                });
            let mut out = String::new();
            for (path, r) in &s.res {
                if let Some((a, b)) = range {
                    match dtstart_of(&r.ics) {
                        Some(t) if t >= a && t < b => {}
                        _ => continue,
                    }
                }
                out.push_str(&format!(
                    "<D:response><D:href>{}</D:href><D:propstat><D:prop><D:getetag>{}</D:getetag></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
                    xml_escape(path),
                    r.etag
                ));
            }
            multistatus(out)
        }
        "calendar-multiget" => {
            let hrefs: Vec<String> = root
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "href")
                .map(|n| n.text().unwrap_or("").trim().to_string())
                .collect();
            if s.multiget_max.map(|m| hrefs.len() > m).unwrap_or(false) {
                return reply(413, "too many hrefs");
            }
            let mut out = String::new();
            for h in hrefs {
                let path = pct_decode(&h);
                match s.res.get(&path) {
                    Some(r) if in_cal(&path) => out.push_str(&format!(
                        "<D:response><D:href>{}</D:href><D:propstat><D:prop><D:getetag>{}</D:getetag><C:calendar-data>{}</C:calendar-data></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
                        xml_escape(&path),
                        r.etag,
                        xml_escape(&r.ics)
                    )),
                    _ => out.push_str(&format!("<D:response><D:href>{}</D:href><D:status>HTTP/1.1 404 Not Found</D:status></D:response>", xml_escape(&h))),
                }
            }
            multistatus(out)
        }
        "sync-collection" => {
            if !s.sync_enabled {
                return Reply {
                    status: 403,
                    headers: vec![],
                    body: "<D:error xmlns:D=\"DAV:\"><D:supported-report/></D:error>".into(),
                };
            }
            let tok = root
                .children()
                .find(|n| n.tag_name().name() == "sync-token")
                .and_then(|n| n.text())
                .unwrap_or("")
                .trim()
                .to_string();
            let since = if tok.is_empty() {
                0
            } else {
                let parts: Vec<&str> = tok.split(':').collect();
                let ok = parts.len() == 5 && parts[3].parse::<u32>().ok() == Some(s.epoch);
                match (ok, parts.get(4).and_then(|v| v.parse::<u64>().ok())) {
                    (true, Some(r)) => r,
                    _ => {
                        return Reply {
                            status: 403,
                            headers: vec![],
                            body: "<D:error xmlns:D=\"DAV:\"><D:valid-sync-token/></D:error>"
                                .into(),
                        }
                    }
                }
            };
            let mut paths: Vec<&String> = vec![];
            for (rev, p) in &s.changes {
                if *rev > since && !paths.contains(&p) {
                    paths.push(p);
                }
            }
            let mut out = String::new();
            for p in paths {
                match s.res.get(p) {
                    Some(r) => out.push_str(&format!(
                        "<D:response><D:href>{}</D:href><D:propstat><D:prop><D:getetag>{}</D:getetag></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
                        xml_escape(p),
                        r.etag
                    )),
                    None => out.push_str(&format!("<D:response><D:href>{}</D:href><D:status>HTTP/1.1 404 Not Found</D:status></D:response>", xml_escape(p))),
                }
            }
            out.push_str(&format!("<D:sync-token>{}</D:sync-token>", token(s)));
            multistatus(out)
        }
        _ => reply(501, "unsupported report"),
    }
}

// ------------------------------------------------------------ PUT / DELETE

fn put(s: &mut St, req: &Request) -> Reply {
    if !in_cal(&req.path) {
        return reply(403, "read-only or outside a calendar");
    }
    let existing = s.res.get(&req.path).map(|r| r.etag.clone());
    if req
        .headers
        .get("if-none-match")
        .map(|v| v == "*")
        .unwrap_or(false)
        && existing.is_some()
    {
        return reply(412, "exists");
    }
    if let Some(im) = req.headers.get("if-match") {
        match &existing {
            None => return reply(if s.put_missing_is_404 { 404 } else { 412 }, "missing"),
            Some(e) if e != im => return reply(412, "etag mismatch"),
            _ => {}
        }
    }
    let etag = store(s, &req.path, &req.body);
    let mut headers = vec![];
    if !s.put_no_etag {
        headers.push(("ETag".to_string(), etag));
    }
    Reply {
        status: if existing.is_some() { 204 } else { 201 },
        headers,
        body: String::new(),
    }
}

fn delete(s: &mut St, req: &Request) -> Reply {
    let Some(r) = s.res.get(&req.path) else {
        return reply(404, "missing");
    };
    if let Some(im) = req.headers.get("if-match") {
        if *im != r.etag {
            return reply(412, "etag mismatch");
        }
    }
    s.res.remove(&req.path);
    s.rev += 1;
    let rev = s.rev;
    s.changes.push((rev, req.path.clone()));
    reply(204, "")
}
