//! The Rosie UI: state, messages, update and view. All networking runs on the core's threads;
//! this module only polls [`State`] from `tick` and draws it.

use crate::client::Client;
use crate::discovery::Discovery;
use crate::identity::Identity;
use crate::model::DeviceInfo;
use crate::server::{channel_decider, Config, PendingOffer, Server};
use crate::state::*;
use crate::Error;
use rosie_app::rosie_platform::{nav_key, Key};
use rosie_app::rosie_ui::gesture::Dir as SwipeDir;
use rosie_app::rosie_ui::icons::Icon;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, AppEnv, Ctx, Flow, RosieApp, TypedKey};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub const ALIAS: &str = "eros";
/// Subfolder of the books root for received books.
pub const BOOKS_SUBDIR: &str = "LocalSend";
/// Subfolder of the books root for everything else received.
pub const DOWNLOADS_SUBDIR: &str = "Downloads";
const OFFER_TIMEOUT: Duration = Duration::from_secs(120);
const LIST_PER_PAGE: usize = 6;
const PIN_MAX: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub receive: bool,
    pub pin: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            receive: true,
            pin: None,
        }
    }
}

impl Settings {
    pub fn load(dir: &Path) -> Settings {
        std::fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(dir.join("settings.json"), b);
        }
    }
}

/// "1.4 MB", "12 KB", "300 B".
pub fn fmt_size(n: u64) -> String {
    const K: f64 = 1024.0;
    let f = n as f64;
    if f < K {
        format!("{n} B")
    } else if f < K * K {
        format!("{:.0} KB", f / K)
    } else if f < K * K * K {
        format!("{:.1} MB", f / (K * K))
    } else {
        format!("{:.2} GB", f / (K * K * K))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    Close,
    Back,
    Poll,
    ToggleReceive,
    OpenPin,
    OpenNearby,
    Refresh,
    Page(i32),
    PickPeer(String),
    Entry(usize),
    Send,
    Key(KeyPress),
    /// USB keyboards attached: the on-screen keyboard hides while there is one.
    Keyboards(u8),
    Accept,
    Decline,
    OpenSession(String),
    CancelTransfer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Nearby,
    Picker,
    /// `None` = the most recent session.
    Transfer(Option<String>),
    Offer,
    PinSetting,
    PinForSend,
}

struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
    size: u64,
}

struct SendRun {
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Result<(), Error>>>>,
}

pub struct LocalSend {
    // config
    data: PathBuf,
    books: PathBuf,
    settings: Settings,
    net: bool,
    identity: Option<Identity>,
    // network
    state: State,
    server: Option<Server>,
    discovery: Option<Discovery>,
    offers: Option<mpsc::Receiver<PendingOffer>>,
    pending: Option<PendingOffer>,
    net_error: Option<String>,
    ip: Option<String>,
    // ui
    screen: Screen,
    page: usize,
    kb: KeyboardState,
    hw: bool,
    pin_text: String,
    notice: Option<String>,
    // picker
    root: PathBuf,
    dir: PathBuf,
    entries: Vec<Entry>,
    selected: Vec<PathBuf>,
    target: Option<Peer>,
    send: Option<SendRun>,
    // polling
    ticks: u32,
    seen_rev: u64,
    soft: bool,
    hard: bool,
    last_draw: Instant,
}

impl LocalSend {
    /// `net = false` starts no sockets (tests, demo).
    pub fn new(env: &AppEnv, net: bool) -> LocalSend {
        let settings = Settings::load(&env.data);
        let mut a = LocalSend::blank(env, settings, net);
        if net {
            a.identity = Identity::load_or_create(&env.data)
                .map_err(|e| a.net_error = Some(e.to_string()))
                .ok();
            a.start_discovery();
            if a.settings.receive {
                a.start_server();
            }
            a.refresh_ip(None);
        }
        a
    }

    fn blank(env: &AppEnv, settings: Settings, net: bool) -> LocalSend {
        LocalSend {
            data: env.data.clone(),
            books: env.books.clone(),
            settings,
            net,
            identity: None,
            state: State::new(),
            server: None,
            discovery: None,
            offers: None,
            pending: None,
            net_error: None,
            ip: None,
            screen: Screen::Home,
            page: 0,
            kb: KeyboardState::default(),
            hw: false,
            pin_text: String::new(),
            notice: None,
            root: env.books.clone(),
            dir: env.books.clone(),
            entries: Vec::new(),
            selected: Vec::new(),
            target: None,
            send: None,
            ticks: 0,
            seen_rev: u64::MAX,
            soft: false,
            hard: false,
            last_draw: Instant::now(),
        }
    }

    /// Seeded state without networking, for screenshots. Scenes: home, offer, nearby, picker, progress, done.
    pub fn demo(env: &AppEnv, scene: &str) -> LocalSend {
        let mut a = LocalSend::blank(
            env,
            Settings {
                receive: true,
                pin: Some("2468".into()),
            },
            false,
        );
        a.ip = Some("192.168.1.42".into());
        let cfg = Config::new("x", "y");
        let dev = |alias: &str, model: &str, ty: &str, fp: &str| {
            let mut d = cfg.device_info(fp, 53317);
            d.alias = alias.into();
            d.device_model = Some(model.into());
            d.device_type = Some(ty.into());
            d
        };
        let st = &a.state;
        st.upsert_peer(
            dev("Pixel of Alex", "Google Pixel 8", "mobile", "a1"),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 23)),
        );
        st.upsert_peer(
            dev("Studio iMac", "macOS", "desktop", "a2"),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 8)),
        );
        st.upsert_peer(
            dev("Living room laptop", "Linux", "desktop", "a3"),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 31)),
        );
        let file = |id: &str, name: &str, size: u64, done: u64, status: FileStatus| FileProgress {
            id: id.into(),
            name: name.into(),
            size,
            transferred: done,
            status,
            path: None,
        };
        let old = Session {
            id: "r0".into(),
            direction: Direction::Receive,
            peer_alias: "Pixel of Alex".into(),
            peer_ip: None,
            files: vec![file(
                "1",
                "Dune.epub",
                1_800_000,
                1_800_000,
                FileStatus::Done,
            )],
            status: SessionStatus::Finished,
        };
        let cur = Session {
            id: "s1".into(),
            direction: if scene == "done" {
                Direction::Receive
            } else {
                Direction::Send
            },
            peer_alias: "Studio iMac".into(),
            peer_ip: None,
            files: vec![
                file(
                    "1",
                    "The Left Hand of Darkness.epub",
                    2_400_000,
                    2_400_000,
                    FileStatus::Done,
                ),
                file(
                    "2",
                    "Solaris.pdf",
                    9_300_000,
                    4_100_000,
                    FileStatus::Transferring,
                ),
                file(
                    "3",
                    "Roadside Picnic.epub",
                    1_100_000,
                    0,
                    FileStatus::Pending,
                ),
            ],
            status: SessionStatus::Active,
        };
        match scene {
            "progress" => {
                a.state.add_session(old);
                a.state.add_session(cur);
                a.screen = Screen::Transfer(None);
            }
            "done" => {
                let mut c = cur;
                for f in c.files.iter_mut() {
                    f.transferred = f.size;
                    f.status = FileStatus::Done;
                }
                c.status = SessionStatus::Finished;
                a.state.add_session(c);
                a.screen = Screen::Transfer(None);
            }
            "offer" => {
                a.state.add_session(old);
                let (tx, _rx) = mpsc::channel();
                let files = [
                    "Neuromancer.epub",
                    "Count Zero.epub",
                    "Mona Lisa Overdrive.epub",
                    "cover.jpg",
                    "notes.txt",
                ]
                .iter()
                .enumerate()
                .map(|(i, n)| crate::model::FileMeta {
                    id: i.to_string(),
                    file_name: n.to_string(),
                    size: 900_000 + i as u64 * 410_000,
                    file_type: String::new(),
                    sha256: None,
                    preview: None,
                    metadata: None,
                })
                .collect();
                a.pending = Some(PendingOffer {
                    offer: Offer {
                        session_id: "o1".into(),
                        from: dev("Pixel of Alex", "Google Pixel 8", "mobile", "a1"),
                        ip: Ipv4Addr::new(192, 168, 1, 23).into(),
                        files,
                    },
                    reply: tx,
                });
                a.screen = Screen::Offer;
            }
            "nearby" => a.screen = Screen::Nearby,
            "picker" => {
                a.target = a.state.peers().first().cloned();
                a.open_picker();
            }
            _ => {
                a.state.add_session(old);
                let mut c = cur;
                c.status = SessionStatus::Finished;
                a.state.add_session(c);
            }
        }
        a
    }

    // ------------------------------------------------------------ network control

    fn own_info(&self) -> Option<DeviceInfo> {
        let id = self.identity.as_ref()?;
        Some(
            self.config().device_info(
                &id.fingerprint,
                self.server
                    .as_ref()
                    .map(|s| s.port())
                    .unwrap_or(crate::DEFAULT_PORT),
            ),
        )
    }

    fn config(&self) -> Config {
        let mut c = Config::new(
            self.books.join(BOOKS_SUBDIR),
            self.books.join(DOWNLOADS_SUBDIR),
        );
        c.alias = ALIAS.into();
        c.pin = self.settings.pin.clone();
        c
    }

    fn start_server(&mut self) {
        let Some(id) = &self.identity else { return };
        let (decider, rx) = channel_decider(OFFER_TIMEOUT);
        match Server::start(self.config(), id, self.state.clone(), decider) {
            Ok(s) => {
                self.server = Some(s);
                self.offers = Some(rx);
                self.net_error = None;
            }
            Err(e) => self.net_error = Some(format!("Cannot listen: {e}")),
        }
    }

    fn stop_server(&mut self) {
        if let Some(s) = self.server.take() {
            s.stop();
        }
        self.offers = None;
    }

    fn start_discovery(&mut self) {
        if let Some(d) = self.discovery.take() {
            d.stop();
        }
        if let Some(info) = self.own_info() {
            match Discovery::start(
                info,
                self.state.clone(),
                crate::DEFAULT_PORT,
                Ipv4Addr::UNSPECIFIED,
            ) {
                Ok(d) => self.discovery = Some(d),
                Err(e) => self.net_error = Some(format!("Discovery failed: {e}")),
            }
        }
    }

    fn refresh_ip(&mut self, cx: Option<&mut Ctx>) {
        if let Some(cx) = cx {
            let ip = cx
                .platform_mut()
                .wifi
                .as_mut()
                .and_then(|w| w.status().ok())
                .and_then(|s| s.ip);
            if ip != self.ip {
                self.ip = ip;
                self.soft = true;
            }
        }
    }

    // ------------------------------------------------------------ helpers

    fn goto(&mut self, s: Screen) -> Flow {
        self.screen = s;
        self.page = 0;
        self.notice = None;
        Flow::Redraw(Change::Screen)
    }

    fn open_picker(&mut self) {
        self.selected.clear();
        self.dir = self.root.clone();
        self.load_dir();
        self.screen = Screen::Picker;
        self.page = 0;
    }

    fn load_dir(&mut self) {
        let mut v: Vec<Entry> = std::fs::read_dir(&self.dir)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if name.starts_with('.') {
                            return None;
                        }
                        let md = e.metadata().ok()?;
                        Some(Entry {
                            name,
                            path: e.path(),
                            is_dir: md.is_dir(),
                            size: md.len(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
        self.entries = v;
    }

    fn current_session(&self) -> Option<Session> {
        match &self.screen {
            Screen::Transfer(Some(id)) => self.state.session(id),
            _ => self.state.sessions().pop(),
        }
    }

    fn start_send(&mut self, pin: Option<String>) {
        let Some(peer) = self.target.clone() else {
            return;
        };
        let Some(own) = self.own_info() else {
            self.notice = Some("Network is not available".into());
            return;
        };
        let paths = self.selected.clone();
        let client = Client::new(own, self.state.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        let result = Arc::new(Mutex::new(None));
        let (c2, r2) = (cancel.clone(), result.clone());
        let _ = std::thread::Builder::new()
            .name("localsend-send".into())
            .spawn(move || {
                let r = client.send_files(&peer, &paths, pin.as_deref(), &c2);
                *r2.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            });
        self.send = Some(SendRun { cancel, result });
        self.screen = Screen::Transfer(None);
        self.page = 0;
    }

    fn poll_send(&mut self) {
        let done = self
            .send
            .as_ref()
            .and_then(|s| s.result.lock().unwrap_or_else(|e| e.into_inner()).take());
        if let Some(r) = done {
            self.send = None;
            self.hard = true;
            match r {
                Err(Error::PinRequired) => {
                    self.pin_text.clear();
                    self.screen = Screen::PinForSend;
                    self.notice = Some("This device needs a PIN.".into());
                }
                Err(Error::Busy) => self.notice = Some("The other device is busy.".into()),
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------ views

    fn view_home(&mut self) -> El<Msg> {
        let pin = self.settings.pin.clone().unwrap_or_else(|| "Off".into());
        let (addr, addr_sub) = match (&self.ip, &self.net_error) {
            (_, Some(e)) => ("Error".to_string(), e.clone()),
            (Some(ip), _) => (ip.clone(), format!("Port {}", crate::DEFAULT_PORT)),
            (None, _) => (
                "Not connected".to_string(),
                "Connect to Wi-Fi to send or receive".to_string(),
            ),
        };
        let mut col = column(vec![])
            .push(
                list_row("Receive files")
                    .subtitle(if self.settings.receive {
                        "Visible to nearby devices"
                    } else {
                        "Hidden, nobody can send to you"
                    })
                    .trailing(Trailing::Toggle(self.settings.receive))
                    .on_tap(Msg::ToggleReceive)
                    .el(),
            )
            .push(
                list_row("Device name")
                    .subtitle("Shown to others")
                    .trailing(Trailing::Text(ALIAS.into()))
                    .el(),
            )
            .push(
                list_row("Address")
                    .subtitle(addr_sub)
                    .trailing(Trailing::Text(addr))
                    .el(),
            )
            .push(
                list_row("PIN for incoming files")
                    .trailing(Trailing::Text(pin))
                    .on_tap(Msg::OpenPin)
                    .el(),
            );
        let sessions = self.state.sessions();
        col = col.push(
            padding(
                Insets::new(XL, MARGIN, S, MARGIN),
                label("RECENT TRANSFERS", CAPTION).el(),
            )
            .el(),
        );
        if sessions.is_empty() {
            col = col.push(
                padding(
                    Insets::xy(MARGIN, S),
                    label("Nothing yet.", BODY.color(INK_2)).el(),
                )
                .el(),
            );
        }
        for s in sessions.iter().rev().take(3) {
            col = col.push(session_row(s).on_tap(Msg::OpenSession(s.id.clone())).el());
        }
        col = col.spacer().push(
            padding(
                Insets::new(0, MARGIN, XL, MARGIN),
                primary("Send files", Msg::OpenNearby)
                    .icon(hero("paper-airplane", Icon::Forward))
                    .el(),
            )
            .el(),
        );
        col.el()
    }

    fn view_nearby(&mut self) -> El<Msg> {
        let peers = self.state.peers();
        let (range, pages) = page_range(peers.len(), LIST_PER_PAGE, self.page);
        self.page = self.page.min(pages - 1);
        let mut col = column(vec![]);
        if peers.is_empty() {
            col = col.flex(
                1,
                center(
                    padding(
                        Insets::all(MARGIN),
                        label("Looking for devices. Open LocalSend on the other device, on the same Wi-Fi.", BODY.color(INK_2)).center().lines(4).el(),
                    )
                    .el(),
                )
                .el(),
            );
        } else {
            let n = range.len();
            for (i, p) in peers[range].iter().enumerate() {
                let model = p.info.device_model.clone().unwrap_or_default();
                let sub = if model.is_empty() {
                    p.ip.to_string()
                } else {
                    format!("{model}, {}", p.ip)
                };
                let mut r = list_row(&p.info.alias)
                    .subtitle(sub)
                    .trailing(Trailing::Chevron)
                    .on_tap(Msg::PickPeer(p.info.fingerprint.clone()));
                if i + 1 == n {
                    r = r.no_divider();
                }
                col = col.push(r.el());
            }
            col = col.spacer();
        }
        if pages > 1 {
            col = col.push(
                padding(
                    Insets::xy(MARGIN, 0),
                    pager(self.page, pages, Msg::Page(-1), Msg::Page(1)).el(),
                )
                .el(),
            );
        }
        col = col.push(
            padding(
                Insets::new(S, MARGIN, XL, MARGIN),
                secondary("Refresh", Msg::Refresh).el(),
            )
            .el(),
        );
        col.el()
    }

    fn view_picker(&mut self) -> El<Msg> {
        let (range, pages) = page_range(self.entries.len(), LIST_PER_PAGE, self.page);
        self.page = self.page.min(pages - 1);
        let mut col = column(vec![]);
        if self.dir != self.root {
            col = col.push(
                list_row("..")
                    .subtitle("Parent folder")
                    .leading(icon(Icon::Back).el())
                    .on_tap(Msg::Back)
                    .el(),
            );
        }
        if self.entries.is_empty() {
            col = col.push(
                padding(
                    Insets::all(MARGIN),
                    label("This folder is empty.", BODY.color(INK_2)).el(),
                )
                .el(),
            );
        }
        for i in range {
            let e = &self.entries[i];
            let sel = self.selected.contains(&e.path);
            let r = if e.is_dir {
                list_row(&e.name)
                    .subtitle("Folder")
                    .leading(icon(hero("folder", Icon::Library)).el())
                    .trailing(Trailing::Chevron)
            } else {
                list_row(&e.name)
                    .subtitle(fmt_size(e.size))
                    .leading(icon(hero("document", Icon::Book)).el())
                    .trailing(Trailing::Toggle(sel))
            };
            col = col.push(r.on_tap(Msg::Entry(i)).el());
        }
        col = col.spacer();
        if pages > 1 {
            col = col.push(
                padding(
                    Insets::xy(MARGIN, 0),
                    pager(self.page, pages, Msg::Page(-1), Msg::Page(1)).el(),
                )
                .el(),
            );
        }
        let n = self.selected.len();
        let b = if n == 0 {
            secondary("Select files to send", Msg::Poll)
        } else {
            primary(
                format!("Send {n} file{}", if n == 1 { "" } else { "s" }),
                Msg::Send,
            )
        };
        col = col.push(padding(Insets::new(S, MARGIN, XL, MARGIN), b.el()).el());
        col.el()
    }

    fn view_transfer(&mut self) -> El<Msg> {
        let Some(s) = self.current_session() else {
            return center(label("No transfer.", BODY.color(INK_2)).el()).el();
        };
        let (range, pages) = page_range(s.files.len(), 5, self.page);
        self.page = self.page.min(pages - 1);
        let who = match s.direction {
            Direction::Receive => format!("From {}", s.peer_alias),
            Direction::Send => format!("To {}", s.peer_alias),
        };
        let (done, total) = (fmt_size(s.transferred_bytes()), fmt_size(s.total_bytes()));
        let mut col = column(vec![])
            .gap(M)
            .padding(Insets::new(L, 0, 0, 0))
            .push(padding(Insets::xy(MARGIN, 0), label(who, HEADLINE).lines(1).el()).el())
            .push(
                padding(
                    Insets::xy(MARGIN, 0),
                    progress(s.fraction())
                        .label(format!("{done} of {total}"))
                        .el(),
                )
                .el(),
            )
            .push(
                padding(
                    Insets::xy(MARGIN, 0),
                    label(status_text(&s), BODY.color(INK_2)).lines(2).el(),
                )
                .el(),
            );
        if let Some(n) = &self.notice {
            col =
                col.push(padding(Insets::xy(MARGIN, 0), label(n.clone(), BODY).lines(2).el()).el());
        }
        let n = range.len();
        let mut list = column(vec![]);
        for (i, f) in s.files[range].iter().enumerate() {
            let t = match &f.status {
                FileStatus::Done => "Done".to_string(),
                FileStatus::Transferring => format!("{:.0}%", f.fraction() * 100.0),
                FileStatus::Pending => "Waiting".into(),
                FileStatus::Skipped => "Skipped".into(),
                FileStatus::Failed(_) => "Failed".into(),
            };
            let mut r = list_row(&f.name)
                .subtitle(fmt_size(f.size))
                .trailing(Trailing::Text(t));
            if i + 1 == n {
                r = r.no_divider();
            }
            list = list.push(r.el());
        }
        col = col.flex(1, list.el());
        if pages > 1 {
            col = col.push(
                padding(
                    Insets::xy(MARGIN, 0),
                    pager(self.page, pages, Msg::Page(-1), Msg::Page(1)).el(),
                )
                .el(),
            );
        }
        let b = if s.status.is_over() {
            primary("Done", Msg::Back)
        } else {
            secondary("Cancel", Msg::CancelTransfer)
        };
        col.push(padding(Insets::new(S, MARGIN, XL, MARGIN), b.el()).el())
            .el()
    }

    fn view_offer(&mut self) -> El<Msg> {
        let Some(p) = &self.pending else {
            return center(label("No offer.", BODY).el()).el();
        };
        let o = p.offer.clone();
        let total: u64 = o.files.iter().map(|f| f.size).sum();
        let (range, pages) = page_range(o.files.len(), 6, self.page);
        self.page = self.page.min(pages - 1);
        let model = o.from.device_model.clone().unwrap_or_default();
        let n = o.files.len();
        let mut col = column(vec![])
            .gap(M)
            .padding(Insets::new(L, 0, 0, 0))
            .push(
                padding(
                    Insets::xy(MARGIN, 0),
                    label(format!("{} wants to send you", o.from.alias), HEADLINE)
                        .lines(2)
                        .el(),
                )
                .el(),
            )
            .push(
                padding(
                    Insets::xy(MARGIN, 0),
                    label(
                        format!(
                            "{n} file{}, {}. {model}",
                            if n == 1 { "" } else { "s" },
                            fmt_size(total)
                        ),
                        BODY.color(INK_2),
                    )
                    .lines(2)
                    .el(),
                )
                .el(),
            );
        let mut list = column(vec![]);
        let cnt = range.len();
        for (i, f) in o.files[range].iter().enumerate() {
            let mut r = list_row(crate::sanitize::sanitize_file_name(&f.file_name))
                .subtitle(fmt_size(f.size))
                .leading(icon(hero("document", Icon::Book)).el());
            if i + 1 == cnt {
                r = r.no_divider();
            }
            list = list.push(r.el());
        }
        col = col.flex(1, list.el());
        if pages > 1 {
            col = col.push(
                padding(
                    Insets::xy(MARGIN, 0),
                    pager(self.page, pages, Msg::Page(-1), Msg::Page(1)).el(),
                )
                .el(),
            );
        }
        col = col.push(
            padding(
                Insets::xy(MARGIN, 0),
                label(
                    format!(
                        "Books are saved to {BOOKS_SUBDIR}, other files to {DOWNLOADS_SUBDIR}."
                    ),
                    CAPTION,
                )
                .lines(2)
                .el(),
            )
            .el(),
        );
        let buttons = row(vec![])
            .gap(L)
            .flex(1, secondary("Decline", Msg::Decline).el())
            .flex(1, primary("Accept", Msg::Accept).icon(Icon::Check).el());
        col.push(padding(Insets::new(S, MARGIN, XL, MARGIN), buttons.el()).el())
            .el()
    }

    fn view_pin(&mut self) -> El<Msg> {
        let setting = self.screen == Screen::PinSetting;
        let hint = if setting {
            "Senders must enter this PIN before they can send to you. Leave empty for no PIN."
        } else {
            self.notice
                .as_deref()
                .unwrap_or("Enter the PIN shown on the other device.")
        };
        let col = column(vec![])
            .gap(M)
            .padding(Insets::new(L, 0, 0, 0))
            .push(
                padding(
                    Insets::xy(MARGIN, 0),
                    text_field(&self.pin_text, "PIN").focused(true).el(),
                )
                .el(),
            )
            .push(
                padding(
                    Insets::xy(MARGIN, 0),
                    label(hint, BODY.color(INK_2)).lines(3).el(),
                )
                .el(),
            )
            .spacer();
        if self.hw {
            col.el()
        } else {
            col.push(
                keyboard(self.kb, Msg::Key)
                    .enter_label(if setting { "Save" } else { "Send" })
                    .el(),
            )
            .el()
        }
    }
}

/// A named Heroicon, or `fallback` if this Rosie does not have it.
fn hero(name: &str, fallback: Icon) -> Icon {
    Icon::named(name).unwrap_or(fallback)
}

fn status_text(s: &Session) -> String {
    let n = s.files.len();
    let d = s.files_done();
    match &s.status {
        SessionStatus::WaitingForDecision => match s.direction {
            Direction::Send => "Waiting for the other device to accept".into(),
            Direction::Receive => "Waiting for your answer".into(),
        },
        SessionStatus::Active => format!("{d} of {n} files done"),
        SessionStatus::Finished => format!("Finished, {d} of {n} files"),
        SessionStatus::Declined => "Declined".into(),
        SessionStatus::Cancelled => "Cancelled".into(),
        SessionStatus::Failed(e) => format!("Failed: {e}"),
    }
}

fn session_row(s: &Session) -> ListRow<Msg> {
    let title = match s.direction {
        Direction::Receive => format!("From {}", s.peer_alias),
        Direction::Send => format!("To {}", s.peer_alias),
    };
    let right = if s.status.is_over() {
        String::new()
    } else {
        format!("{:.0}%", s.fraction() * 100.0)
    };
    let r = list_row(title).subtitle(status_text(s));
    if right.is_empty() {
        r.trailing(Trailing::Chevron)
    } else {
        r.trailing(Trailing::Text(right))
    }
}

impl RosieApp for LocalSend {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        let (title, body) = match self.screen.clone() {
            Screen::Home => ("LocalSend".to_string(), self.view_home()),
            Screen::Nearby => ("Send to".into(), self.view_nearby()),
            Screen::Picker => {
                let rel = self
                    .dir
                    .strip_prefix(&self.root)
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                (
                    if rel.is_empty() {
                        "Choose files".into()
                    } else {
                        rel
                    },
                    self.view_picker(),
                )
            }
            Screen::Transfer(_) => ("Transfer".into(), self.view_transfer()),
            Screen::Offer => ("Incoming files".into(), self.view_offer()),
            Screen::PinSetting => ("PIN".into(), self.view_pin()),
            Screen::PinForSend => ("PIN required".into(), self.view_pin()),
        };
        let close = if self.screen == Screen::Home {
            Msg::Close
        } else {
            Msg::Back
        };
        app_frame(cx, &title, close, body)
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        match msg {
            Msg::Close => {
                if let Some(s) = &self.send {
                    s.cancel.store(true, Ordering::Relaxed);
                }
                Flow::Exit(0)
            }
            Msg::Poll => {
                if self.hard
                    || (self.soft && self.last_draw.elapsed() >= Duration::from_millis(1500))
                {
                    self.hard = false;
                    self.soft = false;
                    self.seen_rev = self.state.revision();
                    self.last_draw = Instant::now();
                    Flow::Redraw(Change::Content)
                } else {
                    Flow::Stay
                }
            }
            Msg::Page(d) => {
                self.page = (self.page as i32 + d).max(0) as usize;
                Flow::Redraw(Change::Content)
            }
            Msg::ToggleReceive => {
                self.settings.receive = !self.settings.receive;
                self.settings.save(&self.data);
                if self.net {
                    if self.settings.receive {
                        self.start_server();
                        self.start_discovery();
                    } else {
                        self.stop_server();
                    }
                }
                Flow::Redraw(Change::Content)
            }
            Msg::OpenPin => {
                self.pin_text = self.settings.pin.clone().unwrap_or_default();
                self.kb = KeyboardState::default();
                self.goto(Screen::PinSetting)
            }
            Msg::Keyboards(n) => {
                if (n > 0) == self.hw {
                    return Flow::Stay;
                }
                self.hw = n > 0;
                Flow::Redraw(Change::Screen)
            }
            Msg::Key(k) => {
                let mut t = std::mem::take(&mut self.pin_text);
                let out = self.kb.apply(k, &mut t);
                t.truncate(PIN_MAX);
                self.pin_text = t;
                match out {
                    Some(KeyPress::Enter) if self.screen == Screen::PinSetting => {
                        let p = self.pin_text.trim().to_string();
                        self.settings.pin = if p.is_empty() { None } else { Some(p) };
                        self.settings.save(&self.data);
                        if self.net && self.server.is_some() {
                            self.stop_server();
                            self.start_server();
                        }
                        self.goto(Screen::Home)
                    }
                    Some(KeyPress::Enter) if self.screen == Screen::PinForSend => {
                        let p = self.pin_text.trim().to_string();
                        self.start_send(Some(p));
                        Flow::Redraw(Change::Screen)
                    }
                    _ => Flow::Redraw(Change::Content),
                }
            }
            Msg::OpenNearby => {
                if let Some(d) = &self.discovery {
                    d.announce();
                }
                self.goto(Screen::Nearby)
            }
            Msg::Refresh => {
                if self.net {
                    self.refresh_ip(Some(cx));
                    self.start_discovery();
                }
                Flow::Redraw(Change::Content)
            }
            Msg::PickPeer(fp) => {
                self.target = self
                    .state
                    .peers()
                    .into_iter()
                    .find(|p| p.info.fingerprint == fp);
                if self.target.is_some() {
                    self.open_picker();
                    return Flow::Redraw(Change::Screen);
                }
                Flow::Redraw(Change::Content)
            }
            Msg::Entry(i) => {
                let Some(e) = self.entries.get(i) else {
                    return Flow::Stay;
                };
                if e.is_dir {
                    self.dir = e.path.clone();
                    self.load_dir();
                    self.page = 0;
                } else if let Some(pos) = self.selected.iter().position(|p| *p == e.path) {
                    self.selected.remove(pos);
                } else {
                    self.selected.push(e.path.clone());
                }
                Flow::Redraw(Change::Content)
            }
            Msg::Send => {
                self.start_send(None);
                Flow::Redraw(Change::Screen)
            }
            Msg::Accept | Msg::Decline => {
                let accept = msg == Msg::Accept;
                if let Some(p) = self.pending.take() {
                    let d = if accept {
                        Decision::AcceptAll
                    } else {
                        Decision::Decline
                    };
                    let ok = p.reply.send(d).is_ok();
                    if accept && ok {
                        return self.goto(Screen::Transfer(None));
                    }
                }
                self.goto(Screen::Home)
            }
            Msg::OpenSession(id) => self.goto(Screen::Transfer(Some(id))),
            Msg::CancelTransfer => {
                if let Some(s) = &self.send {
                    s.cancel.store(true, Ordering::Relaxed);
                }
                if let Some(srv) = &self.server {
                    srv.cancel_active();
                }
                self.hard = true;
                Flow::Redraw(Change::Content)
            }
            Msg::Back => match self.screen.clone() {
                Screen::Home => Flow::Exit(0),
                Screen::Picker if self.dir != self.root => {
                    if let Some(p) = self.dir.parent() {
                        self.dir = p.to_path_buf();
                    }
                    self.load_dir();
                    self.page = 0;
                    Flow::Redraw(Change::Content)
                }
                Screen::Picker => self.goto(Screen::Nearby),
                Screen::PinForSend => self.goto(Screen::Picker),
                Screen::Offer => Flow::Stay,
                _ => self.goto(Screen::Home),
            },
        }
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        match key {
            Key::PageForward => Some(Msg::Page(1)),
            Key::PageBack => Some(Msg::Page(-1)),
            Key::Back => Some(Msg::Back),
            _ => None,
        }
    }

    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        // Text goes into the field while one is open; otherwise navigate as by default.
        if matches!(self.screen, Screen::PinSetting | Screen::PinForSend) {
            if let Some(k) = key.key_press() {
                return Some(Msg::Key(k));
            }
        }
        if key.down {
            nav_key(key.code, key.mods).and_then(|k| self.key(k, cx))
        } else {
            None
        }
    }

    fn devices_changed(&mut self, keyboards: u8, _pointers: u8, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Keyboards(keyboards))
    }

    fn swipe(&mut self, _dir: SwipeDir, _cx: &mut Ctx) -> Option<Msg> {
        None
    }

    fn tick(&mut self, cx: &mut Ctx) -> Option<Msg> {
        self.ticks += 1;
        if self.ticks % 10 == 1 {
            self.refresh_ip(Some(cx));
        }
        if self.pending.is_none() {
            if let Some(p) = self.offers.as_ref().and_then(|r| r.try_recv().ok()) {
                self.pending = Some(p);
                self.screen = Screen::Offer;
                self.page = 0;
                self.hard = true;
            }
        } else if let Some(p) = &self.pending {
            // The server gave up waiting (timeout) or the sender left.
            let waiting = self
                .state
                .session(&p.offer.session_id)
                .map(|s| s.status == SessionStatus::WaitingForDecision)
                .unwrap_or(false);
            if !waiting {
                self.pending = None;
                self.screen = Screen::Home;
                self.hard = true;
            }
        }
        self.poll_send();
        if self.state.revision() != self.seen_rev {
            self.soft = true;
        }
        // Structural changes (a session ending) redraw at once, progress only every 1.5 s.
        if self.hard || self.soft {
            Some(Msg::Poll)
        } else {
            None
        }
    }

    fn tick_every(&self) -> Option<Duration> {
        Some(Duration::from_millis(500))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosie_app::rosie_platform::sim::headless_in;
    use rosie_app::rosie_platform::{Event, TouchPhase};
    use rosie_app::run_with;

    #[test]
    fn sizes() {
        assert_eq!(fmt_size(300), "300 B");
        assert_eq!(fmt_size(2048), "2 KB");
        assert_eq!(fmt_size(1_572_864), "1.5 MB");
    }

    #[test]
    fn settings_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(d.path()), Settings::default());
        let s = Settings {
            receive: false,
            pin: Some("12".into()),
        };
        s.save(d.path());
        assert_eq!(Settings::load(d.path()), s);
    }

    fn tap(x: i32, y: i32, t: u64) -> Vec<Vec<Event>> {
        let e = |phase, time_ms| {
            vec![Event::Touch {
                id: 0,
                phase,
                x,
                y,
                time_ms,
            }]
        };
        vec![e(TouchPhase::Down, t), e(TouchPhase::Up, t + 50)]
    }

    fn env(dir: &Path) -> AppEnv {
        AppEnv::from_lookup(|k| match k {
            "ROSIE_BOOKS" => Some(dir.join("books").display().to_string()),
            "ROSIE_APP_DATA" => Some(dir.join("data").display().to_string()),
            _ => None,
        })
    }

    /// Run the offer scene with a tap script; returns what the server side would have received.
    fn offer_run(x: i32, y: i32) -> Option<Decision> {
        let root = tempfile::tempdir().unwrap();
        let mut app = LocalSend::demo(&env(root.path()), "offer");
        let (tx, rx) = mpsc::channel();
        app.pending.as_mut().unwrap().reply = tx;
        let (p, h) = headless_in(root.path());
        h.borrow_mut().script = tap(x, y, 1000).into();
        run_with(app, p, env(root.path())).unwrap();
        rx.try_recv().ok()
    }

    #[test]
    fn accept_and_decline_reach_the_server() {
        assert_eq!(offer_run(600, 1136), Some(Decision::AcceptAll));
        assert_eq!(offer_run(220, 1136), Some(Decision::Decline));
        assert_eq!(
            offer_run(400, 600),
            None,
            "tapping a file row decides nothing"
        );
    }

    #[test]
    fn picker_lists_folders_first_and_hides_dotfiles() {
        let root = tempfile::tempdir().unwrap();
        let books = root.path().join("books");
        std::fs::create_dir_all(books.join("Zeta")).unwrap();
        std::fs::write(books.join("b.epub"), b"1").unwrap();
        std::fs::write(books.join("A.pdf"), b"22").unwrap();
        std::fs::write(books.join(".hidden"), b"3").unwrap();
        let mut app = LocalSend::demo(&env(root.path()), "picker");
        let names: Vec<_> = app.entries.iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, ["Zeta", "A.pdf", "b.epub"]);
        // Tap the first file row to select it, then Home leaves.
        let (p, h) = headless_in(root.path());
        let mut script = tap(400, 254, 1000);
        script.push(vec![Event::Key {
            key: Key::Home,
            down: true,
            time_ms: 2000,
        }]);
        h.borrow_mut().script = script.into();
        app.target = None;
        assert_eq!(run_with(app, p, env(root.path())).unwrap(), 0);
    }
}
