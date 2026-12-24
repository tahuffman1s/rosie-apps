//! Sender side: register with a peer, prepare-upload, upload, cancel.
//! Peer certificates are self-signed; they are accepted only if their sha256 equals the
//! fingerprint learned through discovery (or any, when none is known, e.g. a manual probe).

use crate::http::{self, Body, Stream};
use crate::identity::fingerprint_of;
use crate::model::{DeviceInfo, FileMeta, PrepareUploadRequest, PrepareUploadResponse};
use crate::state::*;
use crate::{random_id, Error, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const API: &str = "/api/localsend/v2";

#[derive(Debug)]
struct PinVerifier {
    expected: Option<String>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        match &self.expected {
            Some(fp) if !fp.eq_ignore_ascii_case(&fingerprint_of(end_entity.as_ref())) => {
                Err(rustls::Error::General("fingerprint mismatch".into()))
            }
            _ => Ok(rustls::client::danger::ServerCertVerified::assertion()),
        }
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            m,
            c,
            d,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            m,
            c,
            d,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// A target for requests.
#[derive(Debug, Clone)]
pub struct Target {
    pub ip: IpAddr,
    pub port: u16,
    pub https: bool,
    /// Expected certificate fingerprint (https).
    pub fingerprint: Option<String>,
}

impl From<&Peer> for Target {
    fn from(p: &Peer) -> Target {
        Target {
            ip: p.ip,
            port: p.port(),
            https: p.info.is_https(),
            fingerprint: Some(p.info.fingerprint.clone()),
        }
    }
}

fn connect(t: &Target, timeout: Duration) -> Result<Box<dyn Stream>> {
    let addr = SocketAddr::new(t.ip, t.port);
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
    tcp.set_read_timeout(Some(timeout))?;
    tcp.set_write_timeout(Some(Duration::from_secs(30)))?;
    let _ = tcp.set_nodelay(true);
    if !t.https {
        return Ok(Box::new(tcp));
    }
    let provider = crate::provider();
    let cfg = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinVerifier {
            expected: t.fingerprint.clone(),
            provider,
        }))
        .with_no_client_auth();
    let name = ServerName::IpAddress(t.ip.into());
    let conn = rustls::ClientConnection::new(Arc::new(cfg), name)?;
    Ok(Box::new(rustls::StreamOwned::new(conn, tcp)))
}

struct Response {
    status: u16,
    body: Vec<u8>,
}

/// One request on a fresh connection (Connection: close). `body` writes exactly `len` bytes.
fn request(
    t: &Target,
    path: &str,
    len: u64,
    content_type: &str,
    timeout: Duration,
    body: &mut dyn FnMut(&mut dyn Write) -> Result<()>,
) -> Result<Response> {
    let s = connect(t, timeout)?;
    let mut r = http::buf_reader(s);
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: {content_type}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n",
        t.ip, t.port
    );
    {
        let w = r.get_mut();
        w.write_all(head.as_bytes())?;
        body(&mut **w)?;
        w.flush()?;
    }
    let h = http::read_response_head(&mut r)?;
    let status = h.status;
    let body = Body::new(&mut r, &h, true).read_all(8 * 1024 * 1024)?;
    Ok(Response { status, body })
}

fn json_request(
    t: &Target,
    path: &str,
    v: &impl serde::Serialize,
    timeout: Duration,
) -> Result<Response> {
    let data = serde_json::to_vec(v)?;
    request(
        t,
        path,
        data.len() as u64,
        "application/json",
        timeout,
        &mut |w| Ok(w.write_all(&data)?),
    )
}

/// POST /register: tell the peer about us, learn about it. Used by discovery and manual probes.
pub fn register(t: &Target, own: &DeviceInfo) -> Result<DeviceInfo> {
    let mut me = own.clone();
    me.announce = None;
    let r = json_request(t, &format!("{API}/register"), &me, Duration::from_secs(5))?;
    if r.status != 200 {
        return Err(Error::Status(r.status));
    }
    Ok(serde_json::from_slice(&r.body)?)
}

pub fn guess_mime(name: &str) -> &'static str {
    match Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("epub") => "application/epub+zip",
        Some("pdf") => "application/pdf",
        Some("txt") => "text/plain",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("mobi") | Some("azw3") => "application/x-mobipocket-ebook",
        Some("fb2") => "application/x-fictionbook+xml",
        Some("djvu") => "image/vnd.djvu",
        Some("cbz") => "application/vnd.comicbook+zip",
        Some("zip") => "application/zip",
        Some("json") => "application/json",
        Some("html") => "text/html",
        _ => "application/octet-stream",
    }
}

/// A prepared outgoing transfer (visible in [`State`] as a `Send` session).
pub struct SendJob {
    /// Local session id as seen in `State`.
    pub id: String,
    target: Target,
    files: Vec<(FileMeta, PathBuf)>,
}

pub struct Client {
    own: DeviceInfo,
    state: State,
}

impl Client {
    pub fn new(own: DeviceInfo, state: State) -> Client {
        Client { own, state }
    }

    pub fn register(&self, t: &Target) -> Result<DeviceInfo> {
        register(t, &self.own)
    }

    /// Read metadata (size, sha256) of `paths` and add a `Send` session to the state.
    pub fn prepare_send(&self, peer: &Peer, paths: &[PathBuf]) -> Result<SendJob> {
        let mut files = Vec::new();
        for p in paths {
            let md = std::fs::metadata(p)?;
            if !md.is_file() {
                return Err(Error::Other(format!("not a file: {}", p.display())));
            }
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_string();
            let mut f = std::fs::File::open(p)?;
            let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                ctx.update(&buf[..n]);
            }
            let id = random_id(8);
            files.push((
                FileMeta {
                    id,
                    file_name: name.clone(),
                    size: md.len(),
                    file_type: guess_mime(&name).to_string(),
                    sha256: Some(crate::hex(ctx.finish().as_ref())),
                    preview: None,
                    metadata: None,
                },
                p.clone(),
            ));
        }
        if files.is_empty() {
            return Err(Error::Other("no files".into()));
        }
        let id = format!("send-{}", random_id(6));
        self.state.add_session(Session {
            id: id.clone(),
            direction: Direction::Send,
            peer_alias: peer.info.alias.clone(),
            peer_ip: Some(peer.ip),
            files: files
                .iter()
                .map(|(m, p)| FileProgress {
                    id: m.id.clone(),
                    name: m.file_name.clone(),
                    size: m.size,
                    transferred: 0,
                    status: FileStatus::Pending,
                    path: Some(p.clone()),
                })
                .collect(),
            status: SessionStatus::WaitingForDecision,
        });
        Ok(SendJob {
            id,
            target: peer.into(),
            files,
        })
    }

    /// Prepare-upload (waits for the peer's user), then upload each accepted file.
    /// `cancel` aborts and tells the peer. Progress is in the state; the result mirrors the final status.
    pub fn run_send(&self, job: &SendJob, pin: Option<&str>, cancel: &AtomicBool) -> Result<()> {
        let r = self.run_inner(job, pin, cancel);
        let st = match &r {
            Ok(()) => None,
            Err(Error::Declined) => Some(SessionStatus::Declined),
            Err(Error::Cancelled) => Some(SessionStatus::Cancelled),
            Err(e) => Some(SessionStatus::Failed(e.to_string())),
        };
        if let Some(st) = st {
            self.state.set_status(&job.id, st);
        }
        r
    }

    /// Convenience: prepare and run.
    pub fn send_files(
        &self,
        peer: &Peer,
        paths: &[PathBuf],
        pin: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let job = self.prepare_send(peer, paths)?;
        self.run_send(&job, pin, cancel)
    }

    fn run_inner(&self, job: &SendJob, pin: Option<&str>, cancel: &AtomicBool) -> Result<()> {
        let req = PrepareUploadRequest {
            info: self.own.clone(),
            files: job
                .files
                .iter()
                .map(|(m, _)| (m.id.clone(), m.clone()))
                .collect::<BTreeMap<_, _>>(),
        };
        let mut path = format!("{API}/prepare-upload");
        if let Some(p) = pin {
            path.push_str(&format!("?pin={}", http::percent_encode(p)));
        }
        // The receiver's user decides while we wait.
        let resp = json_request(&job.target, &path, &req, Duration::from_secs(180))?;
        let prep: PrepareUploadResponse = match resp.status {
            200 => serde_json::from_slice(&resp.body)?,
            204 => {
                self.state.set_status(&job.id, SessionStatus::Finished);
                return Ok(());
            }
            401 => return Err(Error::PinRequired),
            403 => return Err(Error::Declined),
            409 => return Err(Error::Busy),
            s => return Err(Error::Status(s)),
        };
        self.state.with_session(&job.id, |s| {
            s.status = SessionStatus::Active;
            for f in s.files.iter_mut() {
                if !prep.files.contains_key(&f.id) {
                    f.status = FileStatus::Skipped;
                }
            }
        });
        for (meta, src) in &job.files {
            let Some(token) = prep.files.get(&meta.id) else {
                continue;
            };
            if cancel.load(Ordering::Relaxed) {
                self.send_cancel(job, &prep.session_id);
                return Err(Error::Cancelled);
            }
            match self.upload(job, &prep.session_id, meta, src, token, cancel) {
                Ok(()) => {}
                Err(Error::Cancelled) => {
                    self.send_cancel(job, &prep.session_id);
                    return Err(Error::Cancelled);
                }
                Err(e) => {
                    self.state.file_progress(
                        &job.id,
                        &meta.id,
                        0,
                        FileStatus::Failed(e.to_string()),
                    );
                    self.state.settle(&job.id);
                    return Err(e);
                }
            }
        }
        self.state.settle(&job.id);
        Ok(())
    }

    fn send_cancel(&self, job: &SendJob, session_id: &str) {
        let path = format!(
            "{API}/cancel?sessionId={}",
            http::percent_encode(session_id)
        );
        let _ = request(
            &job.target,
            &path,
            0,
            "application/json",
            Duration::from_secs(5),
            &mut |_| Ok(()),
        );
    }

    fn upload(
        &self,
        job: &SendJob,
        sid: &str,
        meta: &FileMeta,
        src: &Path,
        token: &str,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let path = format!(
            "{API}/upload?sessionId={}&fileId={}&token={}",
            http::percent_encode(sid),
            http::percent_encode(&meta.id),
            http::percent_encode(token)
        );
        let mut file = std::fs::File::open(src)?;
        self.state
            .file_progress(&job.id, &meta.id, 0, FileStatus::Transferring);
        let mut sent = 0u64;
        let mut last = std::time::Instant::now();
        let r = request(
            &job.target,
            &path,
            meta.size,
            "application/octet-stream",
            Duration::from_secs(60),
            &mut |w| {
                let mut buf = vec![0u8; 64 * 1024];
                let mut left = meta.size;
                while left > 0 {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(Error::Cancelled);
                    }
                    let want = buf.len().min(left as usize);
                    let n = file.read(&mut buf[..want])?;
                    if n == 0 {
                        return Err(Error::Other("file shrank while sending".into()));
                    }
                    w.write_all(&buf[..n])?;
                    left -= n as u64;
                    sent += n as u64;
                    if last.elapsed() > Duration::from_millis(250) {
                        last = std::time::Instant::now();
                        self.state
                            .file_progress(&job.id, &meta.id, sent, FileStatus::Transferring);
                    }
                }
                Ok(())
            },
        )?;
        match r.status {
            200 => {
                self.state
                    .file_progress(&job.id, &meta.id, meta.size, FileStatus::Done);
                Ok(())
            }
            403 => Err(Error::Cancelled),
            s => Err(Error::Status(s)),
        }
    }
}
