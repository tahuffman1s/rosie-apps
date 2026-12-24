//! Multicast discovery: announce, answer announcements (register over HTTPS, UDP reply as fallback).

use crate::client::{self, Target};
use crate::model::DeviceInfo;
use crate::state::State;
use crate::Result;
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub struct Discovery {
    sock: Arc<UdpSocket>,
    own: DeviceInfo,
    group: SocketAddrV4,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Discovery {
    /// Bind the multicast port (`0` = ephemeral, for tests), join the group on `interface`
    /// (`UNSPECIFIED` = default route) and start listening. Sends one announcement.
    pub fn start(
        own: DeviceInfo,
        state: State,
        mcast_port: u16,
        interface: Ipv4Addr,
    ) -> Result<Discovery> {
        let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        s.set_reuse_address(true)?;
        #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
        let _ = s.set_reuse_port(true);
        s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, mcast_port)).into())?;
        // Joining can fail on hosts without a multicast route; unicast replies still work then.
        let _ = s.join_multicast_v4(&crate::MULTICAST_ADDR, &interface);
        let _ = s.set_multicast_loop_v4(true);
        let _ = s.set_multicast_ttl_v4(1);
        let sock: UdpSocket = s.into();
        sock.set_read_timeout(Some(Duration::from_millis(500)))?;
        let sock = Arc::new(sock);
        let port = sock.local_addr()?.port();
        let group = SocketAddrV4::new(crate::MULTICAST_ADDR, port);
        let stop = Arc::new(AtomicBool::new(false));
        let (t_sock, t_own, t_stop) = (sock.clone(), own.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("localsend-disco".into())
            .spawn(move || {
                let mut buf = vec![0u8; 8192];
                while !t_stop.load(Ordering::Relaxed) {
                    let Ok((n, from)) = t_sock.recv_from(&mut buf) else {
                        continue;
                    };
                    handle_datagram(&t_sock, &t_own, &state, &buf[..n], from);
                }
            })?;
        let d = Discovery {
            sock,
            own,
            group,
            stop,
            thread: Some(thread),
        };
        d.announce();
        Ok(d)
    }

    /// Port the socket is bound to.
    pub fn local_port(&self) -> u16 {
        self.sock.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    /// Multicast an announcement (call again to refresh the peer list).
    pub fn announce(&self) {
        let mut me = self.own.clone();
        me.announce = Some(true);
        if let Ok(b) = serde_json::to_vec(&me) {
            let _ = self.sock.send_to(&b, self.group);
        }
    }

    /// Legacy/manual discovery: register with a given address (e.g. when multicast does not work).
    pub fn probe(&self, state: &State, ip: IpAddr, port: u16, https: bool) -> Result<DeviceInfo> {
        let t = Target {
            ip,
            port,
            https,
            fingerprint: None,
        };
        let info = client::register(&t, &self.own)?;
        if info.fingerprint != self.own.fingerprint {
            state.upsert_peer(info.clone(), ip);
        }
        Ok(info)
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn handle_datagram(
    sock: &Arc<UdpSocket>,
    own: &DeviceInfo,
    state: &State,
    data: &[u8],
    from: SocketAddr,
) {
    let Ok(peer) = serde_json::from_slice::<DeviceInfo>(data) else {
        return;
    };
    if peer.fingerprint == own.fingerprint {
        return;
    }
    let ip = from.ip();
    state.upsert_peer(peer.clone(), ip);
    if peer.announce != Some(true) {
        return;
    }
    // Answer with a register call to the announcer; if that fails, a UDP reply.
    let (sock, own, state) = (sock.clone(), own.clone(), state.clone());
    let _ = std::thread::Builder::new()
        .name("localsend-reply".into())
        .spawn(move || {
            let t = Target {
                ip,
                port: peer.port.unwrap_or(crate::DEFAULT_PORT),
                https: peer.is_https(),
                fingerprint: Some(peer.fingerprint.clone()),
            };
            match client::register(&t, &own) {
                Ok(info) if info.fingerprint == peer.fingerprint => state.upsert_peer(info, ip),
                _ => {
                    let mut me = own;
                    me.announce = Some(false);
                    if let Ok(b) = serde_json::to_vec(&me) {
                        let _ = sock.send_to(&b, from);
                    }
                }
            }
        });
}
