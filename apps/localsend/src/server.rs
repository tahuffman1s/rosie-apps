//! HTTPS receiver: `/register`, `/info`, `/prepare-upload`, `/upload`, `/cancel`.
//! One thread per connection; one transfer session at a time.

use crate::http::{self, Body, Head, Stream};
use crate::identity::Identity;
use crate::model::{DeviceInfo, FileMeta, PrepareUploadRequest, PrepareUploadResponse};
use crate::sanitize::{is_book, sanitize_file_name, unique_path};
use crate::state::*;
use crate::{random_id, Error, Result};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const API: &str = "/api/localsend/v2";
/// A session with no upload activity for this long no longer blocks new ones.
const IDLE_SESSION: Duration = Duration::from_secs(300);
const MAX_PIN_FAILS: u32 = 5;

#[derive(Debug, Clone)]
pub struct Config {
    pub alias: String,
    pub device_model: Option<String>,
    pub device_type: String,
    pub port: u16,
    pub bind: IpAddr,
    /// Books (by extension) are saved here, e.g. `/mnt/ext1/books`.
    pub library_dir: PathBuf,
    /// Everything else.
    pub downloads_dir: PathBuf,
    pub pin: Option<String>,
}

impl Config {
    pub fn new(library_dir: impl Into<PathBuf>, downloads_dir: impl Into<PathBuf>) -> Config {
        Config {
            alias: "eros".into(),
            device_model: Some("PocketBook InkPad Lite".into()),
            device_type: "mobile".into(),
            port: crate::DEFAULT_PORT,
            bind: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            library_dir: library_dir.into(),
            downloads_dir: downloads_dir.into(),
            pin: None,
        }
    }

    /// Our device info for a given fingerprint and (actual) port.
    pub fn device_info(&self, fingerprint: &str, port: u16) -> DeviceInfo {
        DeviceInfo {
            alias: self.alias.clone(),
            version: crate::PROTOCOL_VERSION.into(),
            device_model: self.device_model.clone(),
            device_type: Some(self.device_type.clone()),
            fingerprint: fingerprint.into(),
            port: Some(port),
            protocol: Some("https".into()),
            download: false,
            announce: None,
        }
    }
}

/// Decides on an incoming offer; may block (it runs on the connection's thread).
pub type Decider = Arc<dyn Fn(&Offer) -> Decision + Send + Sync>;

/// An offer waiting for the UI; answer through `reply`.
pub struct PendingOffer {
    pub offer: Offer,
    pub reply: mpsc::Sender<Decision>,
}

/// A decider that forwards offers to the UI over a channel and waits (up to `timeout`, then declines).
pub fn channel_decider(timeout: Duration) -> (Decider, mpsc::Receiver<PendingOffer>) {
    let (tx, rx) = mpsc::channel::<PendingOffer>();
    let tx = Mutex::new(tx);
    let d: Decider = Arc::new(move |offer: &Offer| {
        let (rtx, rrx) = mpsc::channel();
        let sent = tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(PendingOffer {
                offer: offer.clone(),
                reply: rtx,
            });
        if sent.is_err() {
            return Decision::Decline;
        }
        rrx.recv_timeout(timeout).unwrap_or(Decision::Decline)
    });
    (d, rx)
}

struct Active {
    id: String,
    ip: IpAddr,
    /// fileId -> (token, meta, accepted)
    files: HashMap<String, (String, FileMeta)>,
    last: Instant,
    /// Waiting for the decider; tokens not yet issued.
    deciding: bool,
}

struct Shared {
    cfg: Config,
    info: DeviceInfo,
    state: State,
    decider: Decider,
    active: Mutex<Option<Active>>,
    pin_fails: Mutex<HashMap<IpAddr, u32>>,
    stop: AtomicBool,
}

pub struct Server {
    shared: Arc<Shared>,
    addr: SocketAddr,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub(crate) fn tls_server_config(id: &Identity) -> Result<Arc<rustls::ServerConfig>> {
    let provider = crate::provider();
    let cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![id.cert.clone()], id.clone_key())?;
    Ok(Arc::new(cfg))
}

impl Server {
    /// Bind and start accepting. `cfg.port == 0` picks a free port (see [`Server::port`]).
    pub fn start(
        cfg: Config,
        identity: &Identity,
        state: State,
        decider: Decider,
    ) -> Result<Server> {
        let tls = tls_server_config(identity)?;
        let listener = TcpListener::bind(SocketAddr::new(cfg.bind, cfg.port))?;
        let addr = listener.local_addr()?;
        let info = cfg.device_info(&identity.fingerprint, addr.port());
        let shared = Arc::new(Shared {
            cfg,
            info,
            state,
            decider,
            active: Mutex::new(None),
            pin_fails: Mutex::new(HashMap::new()),
            stop: AtomicBool::new(false),
        });
        let sh = shared.clone();
        let thread = std::thread::Builder::new()
            .name("localsend-accept".into())
            .spawn(move || {
                for conn in listener.incoming() {
                    if sh.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(tcp) = conn else { continue };
                    let (sh, tls) = (sh.clone(), tls.clone());
                    let _ = std::thread::Builder::new()
                        .name("localsend-conn".into())
                        .spawn(move || {
                            let _ = serve_conn(&sh, tls, tcp);
                        });
                }
            })?;
        Ok(Server {
            shared,
            addr,
            thread: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn info(&self) -> &DeviceInfo {
        &self.shared.info
    }

    pub fn state(&self) -> State {
        self.shared.state.clone()
    }

    /// Cancel the running session (receiver side), if any.
    pub fn cancel_active(&self) {
        cancel_active(&self.shared, None);
    }

    pub fn stop(mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        let target = if self.addr.ip().is_unspecified() {
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), self.addr.port())
        } else {
            self.addr
        };
        let _ = TcpStream::connect_timeout(&target, Duration::from_secs(1));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn serve_conn(sh: &Arc<Shared>, tls: Arc<rustls::ServerConfig>, tcp: TcpStream) -> Result<()> {
    tcp.set_read_timeout(Some(Duration::from_secs(30)))?;
    tcp.set_write_timeout(Some(Duration::from_secs(30)))?;
    let _ = tcp.set_nodelay(true);
    let peer_ip = tcp.peer_addr()?.ip();
    let conn = rustls::ServerConnection::new(tls)?;
    let stream: Box<dyn Stream> = Box::new(rustls::StreamOwned::new(conn, tcp));
    let mut r = http::buf_reader(stream);
    loop {
        let head = match http::read_request(&mut r) {
            Ok(Some(h)) => h,
            _ => return Ok(()),
        };
        let close = head.wants_close();
        let (status, body) = match route(sh, &head, &mut r, peer_ip) {
            Ok(x) => x,
            Err(Error::Http(_)) | Err(Error::Json(_)) => (400, Vec::new()),
            Err(Error::Io(_)) => return Ok(()),
            Err(_) => (500, Vec::new()),
        };
        http::write_response(r.get_mut(), status, &body, close)?;
        if close {
            return Ok(());
        }
    }
}

type Reply = (u16, Vec<u8>);

fn json<T: serde::Serialize>(v: &T) -> Result<Reply> {
    Ok((200, serde_json::to_vec(v)?))
}

fn route<R: std::io::BufRead>(
    sh: &Arc<Shared>,
    head: &Head,
    r: &mut R,
    ip: IpAddr,
) -> Result<Reply> {
    let Some(ep) = head.path.strip_prefix(API) else {
        Body::new(r, head, false).drain()?;
        return Ok((404, Vec::new()));
    };
    match (head.method.as_str(), ep) {
        ("GET", "/info") => {
            Body::new(r, head, false).drain()?;
            json(&sh.info)
        }
        ("POST", "/register") => {
            let body = Body::new(r, head, false).read_all(64 * 1024)?;
            let peer: DeviceInfo = serde_json::from_slice(&body)?;
            if peer.fingerprint != sh.info.fingerprint {
                sh.state.upsert_peer(peer, ip);
            }
            json(&sh.info)
        }
        ("POST", "/prepare-upload") => prepare_upload(sh, head, r, ip),
        ("POST", "/upload") => upload(sh, head, r, ip),
        ("POST", "/cancel") => {
            Body::new(r, head, false).drain()?;
            match head.query.get("sessionId") {
                Some(id) if cancel_active(sh, Some((id, ip))) => Ok((200, Vec::new())),
                Some(_) => Ok((403, Vec::new())),
                None => Ok((400, Vec::new())),
            }
        }
        _ => {
            Body::new(r, head, false).drain()?;
            Ok((404, Vec::new()))
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Cancel the active session; with `from`, only if id and ip match.
fn cancel_active(sh: &Shared, from: Option<(&str, IpAddr)>) -> bool {
    let mut g = lock(&sh.active);
    let ok = match (&*g, from) {
        (Some(a), Some((id, ip))) => a.id == id && a.ip == ip,
        (Some(_), None) => true,
        (None, _) => false,
    };
    if ok {
        if let Some(a) = g.take() {
            sh.state.set_status(&a.id, SessionStatus::Cancelled);
        }
    }
    ok
}

fn prepare_upload<R: std::io::BufRead>(
    sh: &Arc<Shared>,
    head: &Head,
    r: &mut R,
    ip: IpAddr,
) -> Result<Reply> {
    let body = Body::new(r, head, false).read_all(4 * 1024 * 1024)?;
    if let Some(pin) = &sh.cfg.pin {
        let mut fails = lock(&sh.pin_fails);
        let n = fails.entry(ip).or_insert(0);
        if *n >= MAX_PIN_FAILS {
            return Ok((429, Vec::new()));
        }
        if head.query.get("pin") != Some(pin) {
            *n += 1;
            return Ok((401, Vec::new()));
        }
        *n = 0;
    }
    let req: PrepareUploadRequest = serde_json::from_slice(&body)?;
    if req.files.is_empty() {
        return Ok((400, Vec::new()));
    }
    let sid = random_id(16);
    {
        let mut g = lock(&sh.active);
        if let Some(a) = &*g {
            if a.last.elapsed() < IDLE_SESSION {
                return Ok((409, Vec::new()));
            }
            let old = a.id.clone();
            sh.state.set_status(&old, SessionStatus::Cancelled);
        }
        *g = Some(Active {
            id: sid.clone(),
            ip,
            files: HashMap::new(),
            last: Instant::now(),
            deciding: true,
        });
    }
    let files: Vec<FileMeta> = req.files.into_values().collect();
    let progress: Vec<FileProgress> = files
        .iter()
        .map(|f| FileProgress {
            id: f.id.clone(),
            name: sanitize_file_name(&f.file_name),
            size: f.size,
            transferred: 0,
            status: FileStatus::Pending,
            path: None,
        })
        .collect();
    sh.state.add_session(Session {
        id: sid.clone(),
        direction: Direction::Receive,
        peer_alias: req.info.alias.clone(),
        peer_ip: Some(ip),
        files: progress,
        status: SessionStatus::WaitingForDecision,
    });
    let offer = Offer {
        session_id: sid.clone(),
        from: req.info,
        ip,
        files: files.clone(),
    };
    let decision = (sh.decider)(&offer);
    let accepted: Vec<&FileMeta> = match &decision {
        Decision::Decline => Vec::new(),
        Decision::AcceptAll => files.iter().collect(),
        Decision::AcceptOnly(ids) => files.iter().filter(|f| ids.contains(&f.id)).collect(),
    };
    let mut g = lock(&sh.active);
    let still_ours = g.as_ref().map(|a| a.id == sid).unwrap_or(false);
    if !still_ours || accepted.is_empty() {
        if still_ours {
            *g = None;
        }
        drop(g);
        let st = if still_ours {
            SessionStatus::Declined
        } else {
            SessionStatus::Cancelled
        };
        sh.state.set_status(&sid, st);
        return Ok((403, Vec::new()));
    }
    let mut tokens = std::collections::BTreeMap::new();
    let a = g.as_mut().expect("checked");
    for f in &accepted {
        let t = random_id(16);
        tokens.insert(f.id.clone(), t.clone());
        a.files.insert(f.id.clone(), (t, (*f).clone()));
    }
    a.deciding = false;
    a.last = Instant::now();
    drop(g);
    sh.state.with_session(&sid, |s| {
        for f in s.files.iter_mut() {
            if !tokens.contains_key(&f.id) {
                f.status = FileStatus::Skipped;
            }
        }
        s.status = SessionStatus::Active;
    });
    json(&PrepareUploadResponse {
        session_id: sid,
        files: tokens,
    })
}

fn upload<R: std::io::BufRead>(
    sh: &Arc<Shared>,
    head: &Head,
    r: &mut R,
    ip: IpAddr,
) -> Result<Reply> {
    let q = |k: &str| head.query.get(k).cloned();
    let (Some(sid), Some(fid), Some(token)) = (q("sessionId"), q("fileId"), q("token")) else {
        Body::new(r, head, false).drain()?;
        return Ok((400, Vec::new()));
    };
    let meta = {
        let mut g = lock(&sh.active);
        match &mut *g {
            Some(a) if a.id == sid && a.ip == ip && !a.deciding => match a.files.get(&fid) {
                Some((t, m)) if *t == token => {
                    let m = m.clone();
                    a.last = Instant::now();
                    m
                }
                _ => {
                    drop(g);
                    Body::new(r, head, false).drain()?;
                    return Ok((403, Vec::new()));
                }
            },
            _ => {
                drop(g);
                Body::new(r, head, false).drain()?;
                return Ok((403, Vec::new()));
            }
        }
    };
    // A token is single use per file: refuse a second upload of a finished/running file.
    let busy = sh.state.with_session(&sid, |s| {
        s.files.iter_mut().find(|f| f.id == fid).map(|f| {
            if f.status == FileStatus::Pending {
                f.status = FileStatus::Transferring;
                false
            } else {
                true
            }
        })
    });
    if busy.flatten() != Some(false) {
        Body::new(r, head, false).drain()?;
        return Ok((409, Vec::new()));
    }

    let name = sanitize_file_name(&meta.file_name);
    let dir = if is_book(&name) {
        &sh.cfg.library_dir
    } else {
        &sh.cfg.downloads_dir
    };
    let fail = |sh: &Shared, msg: &str, part: Option<&PathBuf>| {
        if let Some(p) = part {
            let _ = std::fs::remove_file(p);
        }
        sh.state
            .file_progress(&sid, &fid, 0, FileStatus::Failed(msg.to_string()));
        sh.state.settle(&sid);
    };
    if let Err(e) = std::fs::create_dir_all(dir) {
        fail(sh, &e.to_string(), None);
        return Ok((500, Vec::new()));
    }
    let part = dir.join(format!(
        ".{}.{}.part",
        random_id(4),
        name.chars().take(60).collect::<String>()
    ));
    let mut file = match std::fs::File::create(&part) {
        Ok(f) => f,
        Err(e) => {
            fail(sh, &e.to_string(), None);
            return Ok((500, Vec::new()));
        }
    };
    let mut body = Body::new(r, head, false);
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    let mut last_report = Instant::now();
    let outcome: std::result::Result<(), (u16, String)> = loop {
        let n = match body.read(&mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => n,
            Err(e) => break Err((0, e.to_string())),
        };
        total += n as u64;
        if total > meta.size {
            break Err((400, "more data than announced".into()));
        }
        ctx.update(&buf[..n]);
        if let Err(e) = file.write_all(&buf[..n]) {
            break Err((500, e.to_string()));
        }
        if last_report.elapsed() > Duration::from_millis(250) {
            last_report = Instant::now();
            let cancelled = sh
                .state
                .session(&sid)
                .map(|s| s.status != SessionStatus::Active)
                .unwrap_or(true);
            if cancelled {
                break Err((403, "cancelled".into()));
            }
            sh.state
                .file_progress(&sid, &fid, total, FileStatus::Transferring);
            if let Some(a) = &mut *lock(&sh.active) {
                a.last = Instant::now();
            }
        }
    };
    let outcome = outcome.and_then(|_| {
        if total != meta.size {
            return Err((400, "size mismatch".into()));
        }
        if let Some(want) = &meta.sha256 {
            if !want.is_empty()
                && !want.eq_ignore_ascii_case(&crate::hex(ctx.clone().finish().as_ref()))
            {
                return Err((422, "sha256 mismatch".into()));
            }
        }
        file.flush().map_err(|e| (500, e.to_string()))?;
        file.sync_all().map_err(|e| (500, e.to_string()))
    });
    drop(file);
    match outcome {
        Ok(()) => {
            let dest = unique_path(dir, &name);
            if let Err(e) = std::fs::rename(&part, &dest) {
                fail(sh, &e.to_string(), Some(&part));
                return Ok((500, Vec::new()));
            }
            sh.state.with_session(&sid, |s| {
                if let Some(f) = s.files.iter_mut().find(|f| f.id == fid) {
                    f.transferred = total;
                    f.status = FileStatus::Done;
                    f.path = Some(dest);
                }
            });
            sh.state.settle(&sid);
            if sh
                .state
                .session(&sid)
                .map(|s| s.status.is_over())
                .unwrap_or(true)
            {
                let mut g = lock(&sh.active);
                if g.as_ref().map(|a| a.id == sid).unwrap_or(false) {
                    *g = None;
                }
            }
            Ok((200, Vec::new()))
        }
        Err((code, msg)) => {
            fail(sh, &msg, Some(&part));
            if sh
                .state
                .session(&sid)
                .map(|s| s.status.is_over())
                .unwrap_or(true)
            {
                let mut g = lock(&sh.active);
                if g.as_ref().map(|a| a.id == sid).unwrap_or(false) {
                    *g = None;
                }
            }
            // code 0: connection broke, no point answering.
            if code == 0 {
                Err(Error::Io(std::io::ErrorKind::BrokenPipe.into()))
            } else {
                Ok((code, Vec::new()))
            }
        }
    }
}
