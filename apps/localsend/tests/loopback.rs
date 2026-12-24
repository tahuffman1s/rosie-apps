use rosie_localsend::client::{Client, Target};
use rosie_localsend::discovery::Discovery;
use rosie_localsend::identity::Identity;
use rosie_localsend::server::{channel_decider, Config, Server};
use rosie_localsend::state::*;
use rosie_localsend::Error;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

struct Env {
    _tmp: tempfile::TempDir,
    lib: std::path::PathBuf,
    dl: std::path::PathBuf,
    server: Server,
    srv_state: State,
    client: Client,
    cli_state: State,
    peer: Peer,
    src: std::path::PathBuf,
}

fn env(pin: Option<&str>, decider: rosie_localsend::server::Decider) -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("books");
    let dl = tmp.path().join("dl");
    let src = tmp.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut cfg = Config::new(&lib, &dl);
    cfg.port = 0;
    cfg.bind = IpAddr::V4(Ipv4Addr::LOCALHOST);
    cfg.pin = pin.map(String::from);
    let sid = Identity::generate().unwrap();
    let srv_state = State::new();
    let server = Server::start(cfg.clone(), &sid, srv_state.clone(), decider).unwrap();
    let cid = Identity::generate().unwrap();
    let mut c = Config::new("x", "y");
    c.alias = "sender".into();
    let own = c.device_info(&cid.fingerprint, 1);
    let cli_state = State::new();
    let client = Client::new(own, cli_state.clone());
    let peer = Peer {
        info: server.info().clone(),
        ip: Ipv4Addr::LOCALHOST.into(),
        seen: std::time::Instant::now(),
    };
    Env {
        _tmp: tmp,
        lib,
        dl,
        server,
        srv_state,
        client,
        cli_state,
        peer,
        src,
    }
}

fn write(dir: &Path, name: &str, data: &[u8]) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, data).unwrap();
    p
}

fn accept_all() -> rosie_localsend::server::Decider {
    Arc::new(|_| Decision::AcceptAll)
}

#[test]
fn send_files_end_to_end() {
    let e = env(None, accept_all());
    let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let a = write(&e.src, "book.epub", &big);
    let b = write(&e.src, "pic.jpg", b"jpegdata");
    e.client
        .send_files(&e.peer, &[a, b], None, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(std::fs::read(e.lib.join("book.epub")).unwrap(), big);
    assert_eq!(std::fs::read(e.dl.join("pic.jpg")).unwrap(), b"jpegdata");
    let s = &e.srv_state.sessions()[0];
    assert_eq!(s.status, SessionStatus::Finished);
    assert_eq!(s.files_done(), 2);
    assert_eq!(s.peer_alias, "sender");
    let c = &e.cli_state.sessions()[0];
    assert_eq!(
        (c.direction, c.status.clone()),
        (Direction::Send, SessionStatus::Finished)
    );
    assert!((c.fraction() - 1.0).abs() < 1e-6);
    // Same name again does not overwrite.
    let a2 = write(&e.src, "book.epub", b"second");
    e.client
        .send_files(&e.peer, &[a2], None, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        std::fs::read(e.lib.join("book (1).epub")).unwrap(),
        b"second"
    );
    // No partial files left behind.
    assert!(std::fs::read_dir(&e.lib).unwrap().all(|f| !f
        .unwrap()
        .file_name()
        .to_string_lossy()
        .ends_with(".part")));
    e.server.stop();
}

#[test]
fn decline_and_accept_subset() {
    let e = env(None, Arc::new(|_| Decision::Decline));
    let a = write(&e.src, "a.bin", b"x");
    let r = e
        .client
        .send_files(&e.peer, &[a], None, &AtomicBool::new(false));
    assert!(matches!(r, Err(Error::Declined)), "{r:?}");
    assert_eq!(e.cli_state.sessions()[0].status, SessionStatus::Declined);
    assert_eq!(e.srv_state.sessions()[0].status, SessionStatus::Declined);
    assert!(!e.dl.join("a.bin").exists());
    e.server.stop();

    let e = env(
        None,
        Arc::new(|o: &Offer| {
            let keep = o
                .files
                .iter()
                .find(|f| f.file_name == "keep.pdf")
                .unwrap()
                .id
                .clone();
            Decision::AcceptOnly(vec![keep])
        }),
    );
    let a = write(&e.src, "keep.pdf", b"k");
    let b = write(&e.src, "drop.pdf", b"d");
    e.client
        .send_files(&e.peer, &[a, b], None, &AtomicBool::new(false))
        .unwrap();
    assert!(e.lib.join("keep.pdf").exists() && !e.lib.join("drop.pdf").exists());
    e.server.stop();
}

#[test]
fn pin_is_enforced_and_rate_limited() {
    let e = env(Some("1234"), accept_all());
    let a = write(&e.src, "a.bin", b"x");
    let no = AtomicBool::new(false);
    assert!(matches!(
        e.client
            .send_files(&e.peer, std::slice::from_ref(&a), None, &no),
        Err(Error::PinRequired)
    ));
    assert!(matches!(
        e.client
            .send_files(&e.peer, std::slice::from_ref(&a), Some("0000"), &no),
        Err(Error::PinRequired)
    ));
    e.client
        .send_files(&e.peer, std::slice::from_ref(&a), Some("1234"), &no)
        .unwrap();
    for _ in 0..5 {
        let _ = e
            .client
            .send_files(&e.peer, std::slice::from_ref(&a), Some("bad"), &no);
    }
    assert!(matches!(
        e.client.send_files(&e.peer, &[a], Some("1234"), &no),
        Err(Error::Status(429))
    ));
    e.server.stop();
}

#[test]
fn wrong_fingerprint_is_rejected() {
    let e = env(None, accept_all());
    let mut peer = e.peer.clone();
    peer.info.fingerprint = "00".repeat(32);
    let a = write(&e.src, "a.bin", b"x");
    let r = e
        .client
        .send_files(&peer, &[a], None, &AtomicBool::new(false));
    assert!(r.is_err());
    assert!(e.srv_state.sessions().is_empty());
    e.server.stop();
}

#[test]
fn register_and_info() {
    let e = env(None, accept_all());
    let t = Target {
        ip: e.peer.ip,
        port: e.peer.port(),
        https: true,
        fingerprint: None,
    };
    let info = e.client.register(&t).unwrap();
    assert_eq!(info.alias, "eros");
    assert_eq!(info.fingerprint, e.server.info().fingerprint);
    assert_eq!(e.srv_state.peers()[0].info.alias, "sender");
    e.server.stop();
}

#[test]
fn channel_decider_roundtrip() {
    let (d, rx) = channel_decider(Duration::from_secs(10));
    let e = env(None, d);
    let ui = std::thread::spawn(move || {
        let p = rx.recv().unwrap();
        assert_eq!(p.offer.files.len(), 1);
        p.reply.send(Decision::AcceptAll).unwrap();
    });
    let a = write(&e.src, "n.bin", b"hello");
    e.client
        .send_files(&e.peer, &[a], None, &AtomicBool::new(false))
        .unwrap();
    ui.join().unwrap();
    assert_eq!(std::fs::read(e.dl.join("n.bin")).unwrap(), b"hello");
    e.server.stop();
}

#[test]
fn announce_datagram_registers_both_ways() {
    let e = env(None, accept_all());
    // A discovery instance for the client side on an ephemeral port; deliver the server's announcement by unicast.
    let own = e.client_info();
    let disc = Discovery::start(own, e.cli_state.clone(), 0, Ipv4Addr::UNSPECIFIED).unwrap();
    let mut ann = e.server.info().clone();
    ann.announce = Some(true);
    let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    sock.send_to(
        &serde_json::to_vec(&ann).unwrap(),
        ("127.0.0.1", disc.local_port()),
    )
    .unwrap();
    for _ in 0..50 {
        if !e.srv_state.peers().is_empty() && !e.cli_state.peers().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(e.cli_state.peers()[0].info.alias, "eros");
    // The responder registered itself at the announced server.
    assert_eq!(e.srv_state.peers()[0].info.alias, "sender");
    disc.stop();
    e.server.stop();
}

impl Env {
    fn client_info(&self) -> rosie_localsend::model::DeviceInfo {
        let mut i =
            Config::new("x", "y").device_info(&Identity::generate().unwrap().fingerprint, 1);
        i.alias = "sender".into();
        i
    }
}
