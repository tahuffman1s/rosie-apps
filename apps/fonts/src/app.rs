//! The Rosie UI of the Fonts app: state, messages, update and view. Installs, removals and list
//! refreshes run on the core's job thread (`job`); this module polls it from `tick` and draws.

use crate::catalog::{Catalogue, Category, Face, Family};
use crate::fmt_size;
use crate::install::{InstallError, Installer, Status};
use crate::job::Job;
use crate::net::{NetError, Transport, UreqTransport};
use crate::refresh::{load_cached, DEFAULT_BASE};
use crate::sample;
use rosie_app::rosie_platform::{Key, WifiState};
use rosie_app::rosie_ui::canvas::GreyImage;
use rosie_app::rosie_ui::icons::Icon;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, AppEnv, Ctx, Flow, RosieApp};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const ROWS_PER_PAGE: usize = 7;
const ROW_PX: u32 = 104;
const TICK: Duration = Duration::from_millis(500);
/// Progress is redrawn at most this often ...
pub const REDRAW_EVERY: Duration = Duration::from_secs(2);
/// ... and only after it moved this much (fraction of the whole).
pub const REDRAW_STEP: f32 = 0.05;
/// Ticks to wait for Wi-Fi after "Turn on Wi-Fi" (20 s).
const WIFI_WAIT_TICKS: u32 = 40;
const SAMPLE_PX: f32 = 30.0;
const SAMPLE_W: u32 = 745;
const SAMPLE_H: u32 = 300;
const LATIN_SAMPLE: &str = "Every page is set in this face: the quick brown fox jumps over the lazy dog, and a long story begins to read well.";

/// Whether a running download's progress bar should be redrawn now.
pub fn should_redraw(last_fraction: f32, now_fraction: f32, elapsed: Duration) -> bool {
    elapsed >= REDRAW_EVERY && now_fraction - last_fraction >= REDRAW_STEP - 1e-6
}

/// "3.1 of 12.7 MB": the unit is shown once when both numbers share it.
pub fn progress_text(done: u64, total: u64) -> String {
    let (d, t) = (fmt_size(done), fmt_size(total));
    match (d.rsplit_once(' '), t.rsplit_once(' ')) {
        (Some((dn, du)), Some((_, tu))) if du == tu => format!("{dn} of {t}"),
        _ => format!("{d} of {t}"),
    }
}

/// Human licence name for an SPDX id; the id itself when unknown.
pub fn licence_name(spdx: &str) -> String {
    match spdx {
        "OFL-1.1" => "SIL Open Font License 1.1".into(),
        "Apache-2.0" => "Apache License 2.0".into(),
        "UFL-1.0" => "Ubuntu Font Licence 1.0".into(),
        "MIT" => "MIT License".into(),
        other => other.into(),
    }
}

fn face_name(f: Face) -> &'static str {
    match f {
        Face::Regular => "Regular",
        Face::Italic => "Italic",
        Face::Bold => "Bold",
        Face::BoldItalic => "Bold Italic",
        Face::Medium => "Medium",
    }
}

fn styles_text(f: &Family) -> String {
    [
        Face::Regular,
        Face::Italic,
        Face::Bold,
        Face::BoldItalic,
        Face::Medium,
    ]
    .iter()
    .filter(|x| f.files.iter().any(|ff| ff.face == **x))
    .map(|x| face_name(*x))
    .collect::<Vec<_>>()
    .join(", ")
}

fn scripts_text(f: &Family) -> String {
    f.scripts
        .iter()
        .map(|s| {
            let s = s.replace('-', " ");
            let mut c = s.chars();
            c.next()
                .map(|h| h.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Subtitle of a list row: "Serif · 4 styles · 1.2 MB".
pub fn row_subtitle(f: &Family) -> String {
    let n = f.files.len();
    format!(
        "{} · {} style{} · {}",
        f.category.label(),
        n,
        if n == 1 { "" } else { "s" },
        fmt_size(f.total_size())
    )
}

/// Scale `(w, h)` down to fit `(max_w, max_h)`, keeping the aspect; never up.
fn fit(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let (w, h) = (w.max(1) as u64, h.max(1) as u64);
    let s_num = (max_w as u64 * h).min(max_h as u64 * w).min(w * h);
    // scale = min(max_w/w, max_h/h, 1)
    let (nw, nh) = if s_num == w * h {
        (w, h)
    } else {
        (w * s_num / (w * h), h * s_num / (w * h))
    };
    (nw.max(1) as u32, nh.max(1) as u32)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    Close,
    Back,
    Poll,
    Page(i32),
    Filter(usize),
    Open(String),
    /// Download / Update / Repair / Retry on the detail screen.
    Install(String),
    AskRemove(String),
    ConfirmRemove(String),
    CancelJob,
    Refresh,
    TurnOnWifi,
    Retry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    List,
    Detail(String),
    Confirm(String),
    WifiOff,
    NoNetwork,
    Connecting,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Pending {
    Install(String),
    Refresh,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Install(String),
    Remove(String),
    Refresh,
}

struct Running {
    job: Job,
    kind: Kind,
    cancelling: bool,
    /// Fraction at the last redraw.
    drawn: f32,
    since_draw: Duration,
}

enum Net {
    Ready,
    RadioOff,
    NoDevice,
    NotConnected,
}

/// Seeded progress for screenshots (demo only).
struct FakeProgress {
    id: String,
    done: u64,
    total: u64,
}

pub struct Fonts {
    data: std::path::PathBuf,
    catalogue: Catalogue,
    installer: Arc<Installer>,
    transport: Arc<dyn Transport + Send + Sync>,
    pubkey: String,
    statuses: HashMap<String, Status>,
    previews: HashMap<String, Option<Rc<GreyImage>>>,
    samples: HashMap<String, Option<Rc<GreyImage>>>,
    // ui
    screen: Screen,
    filter: usize,
    page: usize,
    /// One-line result of the last list refresh.
    list_notice: Option<String>,
    /// (family id, message) shown on that family's detail screen.
    note: Option<(String, String, bool)>,
    pending: Option<Pending>,
    wifi_note: Option<String>,
    wait_ticks: u32,
    // work
    run: Option<Running>,
    redraw: Option<Change>,
    fake: Option<FakeProgress>,
    /// Tests: `tick` waits for a running job to end.
    join_in_tick: bool,
}

impl Fonts {
    /// The real app: network through ureq, installer on `<books>/fonts`.
    pub fn new(env: &AppEnv) -> Fonts {
        let installer = Installer::new(&env.books, &env.data);
        Fonts::with_parts(
            env,
            installer,
            Arc::new(UreqTransport::new()),
            rosie_update::RELEASE_PUBLIC_KEY.to_string(),
        )
    }

    /// Everything injected (tests, demo). Loads the cached catalogue with `pubkey`.
    pub fn with_parts(
        env: &AppEnv,
        installer: Installer,
        transport: Arc<dyn Transport + Send + Sync>,
        pubkey: String,
    ) -> Fonts {
        let catalogue =
            crate::catalog::pick(crate::catalog::builtin(), load_cached(&env.data, &pubkey));
        Fonts::with_catalogue(env, catalogue, installer, transport, pubkey)
    }

    pub fn with_catalogue(
        env: &AppEnv,
        catalogue: Catalogue,
        installer: Installer,
        transport: Arc<dyn Transport + Send + Sync>,
        pubkey: String,
    ) -> Fonts {
        installer.set_catalogue_version(catalogue.version);
        installer.cleanup_stale_partials(&catalogue);
        let mut a = Fonts {
            data: env.data.clone(),
            catalogue,
            installer: Arc::new(installer),
            transport,
            pubkey,
            statuses: HashMap::new(),
            previews: HashMap::new(),
            samples: HashMap::new(),
            screen: Screen::List,
            filter: 0,
            page: 0,
            list_notice: None,
            note: None,
            pending: None,
            wifi_note: None,
            wait_ticks: 0,
            run: None,
            redraw: None,
            fake: None,
            join_in_tick: false,
        };
        a.recompute_statuses();
        a
    }

    /// Tests: make `tick` wait (up to 10 s) for a running job so scripts are deterministic.
    pub fn join_jobs_in_tick(&mut self) {
        self.join_in_tick = true;
    }

    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    // ---------------------------------------------------------------- helpers

    fn recompute_statuses(&mut self) {
        self.statuses = self
            .catalogue
            .families
            .iter()
            .map(|f| (f.id.clone(), self.installer.status(f)))
            .collect();
    }

    fn recompute_status(&mut self, id: &str) {
        if let Some(f) = self.catalogue.family(id) {
            let s = self.installer.status(f);
            self.statuses.insert(id.to_string(), s);
        }
        self.samples.remove(id);
    }

    fn status(&self, id: &str) -> Status {
        self.statuses
            .get(id)
            .copied()
            .unwrap_or(Status::NotInstalled)
    }

    fn visible(&self) -> Vec<usize> {
        self.catalogue
            .families
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                self.filter == 0 || Category::ALL.get(self.filter - 1) == Some(&f.category)
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn busy(&self) -> bool {
        self.run.is_some()
    }

    /// (done, total) of the running install of `id`.
    fn progress_of(&self, id: &str) -> Option<(u64, u64)> {
        if let Some(f) = &self.fake {
            if f.id == id {
                return Some((f.done, f.total));
            }
        }
        let r = self.run.as_ref()?;
        match &r.kind {
            Kind::Install(i) if i == id => {
                let s = r.job.snapshot();
                Some((s.done, s.total))
            }
            _ => None,
        }
    }

    fn goto(&mut self, s: Screen) -> Flow {
        self.screen = s;
        Flow::Redraw(Change::Screen)
    }

    fn preview(&mut self, id: &str) -> Option<Rc<GreyImage>> {
        if !self.previews.contains_key(id) {
            let img = self
                .catalogue
                .family(id)
                .and_then(sample::decode_preview)
                .map(Rc::new);
            self.previews.insert(id.to_string(), img);
        }
        self.previews.get(id).cloned().flatten()
    }

    fn regular_path(&self, f: &Family) -> Option<std::path::PathBuf> {
        let ff = f
            .files
            .iter()
            .find(|x| x.face == Face::Regular)
            .or(f.files.first())?;
        Some(self.installer.fonts_dir.join(&ff.file))
    }

    /// The paragraph rendered in the downloaded regular face (cached; first show renders).
    fn sample_image(&mut self, id: &str) -> Option<Rc<GreyImage>> {
        if !self.samples.contains_key(id) {
            let img = self.catalogue.family(id).and_then(|f| {
                // Native sample only: some script fonts (Arabic, Hebrew, ...) have no Latin glyphs.
                let text = family_sample(f).unwrap_or_else(|| LATIN_SAMPLE.to_string());
                sample::render(&self.regular_path(f)?, &text, SAMPLE_PX, SAMPLE_W, SAMPLE_H)
            });
            self.samples.insert(id.to_string(), img.map(Rc::new));
        }
        self.samples.get(id).cloned().flatten()
    }

    fn net_check(cx: &mut Ctx) -> Net {
        match cx.platform_mut().wifi.as_mut() {
            None => Net::NoDevice,
            Some(w) if !w.enabled() => Net::RadioOff,
            Some(w) => match w.status() {
                Ok(s) if s.state == WifiState::Connected => Net::Ready,
                _ => Net::NotConnected,
            },
        }
    }

    /// Check Wi-Fi, then start `p` or show the Wi-Fi screen that explains what is missing.
    fn begin(&mut self, p: Pending, cx: &mut Ctx) -> Flow {
        match Self::net_check(cx) {
            Net::Ready => self.start(p),
            Net::RadioOff | Net::NoDevice => {
                self.pending = Some(p);
                self.wifi_note = None;
                self.goto(Screen::WifiOff)
            }
            Net::NotConnected => {
                self.pending = Some(p);
                self.goto(Screen::NoNetwork)
            }
        }
    }

    fn start(&mut self, p: Pending) -> Flow {
        self.pending = None;
        match p {
            Pending::Install(id) => {
                let Some(f) = self.catalogue.family(&id).cloned() else {
                    return self.goto(Screen::List);
                };
                if self.note.as_ref().is_some_and(|n| n.0 == id) {
                    self.note = None;
                }
                let job = Job::start_install(self.installer.clone(), f, self.transport.clone());
                self.run = Some(Running {
                    job,
                    kind: Kind::Install(id.clone()),
                    cancelling: false,
                    drawn: 0.0,
                    since_draw: Duration::ZERO,
                });
                self.goto(Screen::Detail(id))
            }
            Pending::Refresh => {
                let job = Job::start_refresh(
                    self.transport.clone(),
                    DEFAULT_BASE.into(),
                    self.pubkey.clone(),
                    self.data.clone(),
                    self.catalogue.version,
                );
                self.run = Some(Running {
                    job,
                    kind: Kind::Refresh,
                    cancelling: false,
                    drawn: 0.0,
                    since_draw: Duration::ZERO,
                });
                self.list_notice = None;
                self.goto(Screen::List)
            }
        }
    }

    /// Collect a finished job: update caches and messages.
    fn finish(&mut self) {
        let Some(r) = self.run.take() else { return };
        let s = r.job.snapshot();
        let result = s.finished.clone().unwrap_or(Ok(()));
        match r.kind {
            Kind::Install(id) => {
                self.recompute_status(&id);
                match result {
                    Ok(()) => self.note = None,
                    Err(_) if s.cancelled => {
                        self.note = Some((
                            id,
                            "Download stopped. Download again to resume.".into(),
                            false,
                        ));
                    }
                    Err(m) => self.note = Some((id, m, true)),
                }
            }
            Kind::Remove(id) => {
                self.recompute_status(&id);
                self.note = match result {
                    Ok(()) => Some((id, "Removed.".into(), false)),
                    Err(m) => Some((id, m, false)),
                };
            }
            Kind::Refresh => match result {
                Ok(()) => match r.job.take_catalogue() {
                    Some(c) => {
                        self.list_notice = Some(format!("New list: {} fonts.", c.families.len()));
                        self.installer.set_catalogue_version(c.version);
                        self.installer.cleanup_stale_partials(&c);
                        self.catalogue = c;
                        self.previews.clear();
                        self.samples.clear();
                        self.page = 0;
                        self.recompute_statuses();
                    }
                    None => self.list_notice = Some("The list is up to date.".into()),
                },
                Err(m) => self.list_notice = Some(m),
            },
        }
    }

    fn cancel_job(&mut self) {
        if let Some(r) = &mut self.run {
            r.job.cancel();
            r.cancelling = true;
        }
    }

    // ---------------------------------------------------------------- views

    fn row_trailing(&self, id: &str) -> El<Msg> {
        let text = match (self.progress_of(id), self.status(id)) {
            (Some((d, t)), _) => Some(format!(
                "{}%",
                (d as f64 * 100.0 / t.max(1) as f64).floor() as u32
            )),
            (None, Status::Installed) => Some("Installed".into()),
            (None, Status::Changed) => Some("Update".into()),
            (None, Status::Incomplete) => Some("Incomplete".into()),
            _ => None,
        };
        match text {
            Some(t) => sized(
                Some(140),
                None,
                label(t, BODY.color(INK_2)).right().lines(1).el(),
            )
            .el(),
            None => sized(
                Some(32),
                None,
                icon(Icon::ChevronRight).size(32).grey(INK_2).el(),
            )
            .el(),
        }
    }

    fn family_row(&mut self, i: usize, last: bool) -> El<Msg> {
        let f = self.catalogue.families[i].clone();
        let title: El<Msg> = match self.preview(&f.id) {
            Some(img) => {
                let (w, h) = fit(img.width, img.height, 420, 44);
                sized(Some(w), Some(h), image(img).outline(false).radius(0.0).el()).el()
            }
            None => label(f.name.clone(), HEADLINE).lines(1).el(),
        };
        let left = column(vec![])
            .gap(S)
            .cross(Cross::Start)
            .push(title)
            .push(label(row_subtitle(&f), CAPTION).lines(1).el());
        let r = row(vec![])
            .gap(M)
            .padding(Insets::xy(MARGIN, 0))
            .flex(1, left.el())
            .push(self.row_trailing(&f.id));
        let mut col = column(vec![]).fixed(ROW_PX - 1, r.el());
        col = col.push(if last {
            spacer_el()
        } else {
            padding(Insets::xy(MARGIN, 0), divider().el()).el()
        });
        tappable(sized(None, Some(ROW_PX), col.el()).el(), Msg::Open(f.id)).el()
    }

    fn view_list(&mut self) -> El<Msg> {
        let mut labels = vec!["All".to_string()];
        labels.extend(Category::ALL.iter().map(|c| c.label().to_string()));
        let vis = self.visible();
        let (range, pages) = page_range(vis.len(), ROWS_PER_PAGE, self.page);
        self.page = self.page.min(pages - 1);
        let mut col = column(vec![]).push(
            padding(
                Insets::xy(MARGIN, S),
                segmented(labels, self.filter, Msg::Filter).el(),
            )
            .el(),
        );
        if vis.is_empty() {
            col = col.flex(
                1,
                center(label("No fonts in this list.", BODY.color(INK_2)).el()).el(),
            );
        } else {
            let n = range.len();
            for (k, idx) in vis[range].iter().enumerate() {
                col = col.push(self.family_row(*idx, k + 1 == n));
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
        let refreshing = matches!(self.run.as_ref().map(|r| &r.kind), Some(Kind::Refresh));
        let notice = if refreshing {
            Some("Checking…".to_string())
        } else {
            self.list_notice.clone()
        };
        if let Some(n) = notice {
            col = col.push(
                padding(
                    Insets::new(S, MARGIN, 0, MARGIN),
                    label(n, CAPTION).lines(2).el(),
                )
                .el(),
            );
        }
        let b = if refreshing {
            secondary("Checking…", Msg::Poll)
        } else {
            secondary("Update list", Msg::Refresh)
        };
        col.push(padding(Insets::new(S, MARGIN, XL, MARGIN), b.el()).el())
            .el()
    }

    fn fact(k: &str, v: String) -> El<Msg> {
        row(vec![])
            .gap(M)
            .cross(Cross::Start)
            .fixed(170, label(k, CAPTION).lines(1).el())
            .flex(1, label(v, BODY).lines(2).el())
            .el()
    }

    fn view_detail(&mut self, id: &str) -> El<Msg> {
        let Some(f) = self.catalogue.family(id).cloned() else {
            return center(label("Font not found.", BODY).el()).el();
        };
        let st = self.status(id);
        let installed = matches!(st, Status::Installed | Status::Changed);
        let prog = self.progress_of(id);
        let running_here = prog.is_some();
        let mut col = column(vec![])
            .gap(M)
            .padding(Insets::new(S, MARGIN, 0, MARGIN));

        // Preview: a real sample once installed, else the name from the catalogue.
        let sample_img = if installed {
            self.sample_image(id)
        } else {
            None
        };
        match sample_img {
            Some(img) => {
                col = col.push(
                    sized(
                        Some(img.width),
                        Some(img.height),
                        image(img).outline(false).radius(0.0).el(),
                    )
                    .el(),
                );
            }
            None => {
                if let Some(img) = self.preview(id) {
                    let (w, h) = fit(img.width, img.height, 745, 120);
                    col = col.push(
                        sized(Some(w), Some(h), image(img).outline(false).radius(0.0).el()).el(),
                    );
                }
                col = col.push(
                    label("Preview of the name; download for a full sample.", CAPTION)
                        .lines(2)
                        .el(),
                );
            }
        }
        if !f.description.is_empty() {
            col = col.push(label(f.description.clone(), BODY).lines(3).el());
        }
        let mut facts = column(vec![]).gap(S);
        facts = facts.push(Self::fact("Category", f.category.label().into()));
        facts = facts.push(Self::fact("Styles", styles_text(&f)));
        if !f.scripts.is_empty() {
            facts = facts.push(Self::fact("Scripts", scripts_text(&f)));
        }
        if !f.designer.is_empty() {
            facts = facts.push(Self::fact("Designer", f.designer.clone()));
        }
        facts = facts.push(Self::fact("Licence", licence_name(&f.licence)));
        facts = facts.push(Self::fact("Download", fmt_size(f.total_size())));
        col = col.push(facts.el());
        col = col.push(
            label("The licence text is saved next to the font files.", CAPTION)
                .lines(2)
                .el(),
        );
        if installed {
            col = col.push(
                label("Choose it in Settings > Font and layout > Font.", BODY)
                    .lines(2)
                    .el(),
            );
        }
        if let Some((nid, msg, _)) = &self.note {
            if nid == id {
                col = col.push(label(msg.clone(), BODY).lines(3).el());
            }
        }
        col = col.spacer();

        // Actions.
        let retry = self.note.as_ref().is_some_and(|(n, _, r)| n == id && *r);
        let action: El<Msg> = if running_here {
            let (d, t) = prog.unwrap_or((0, 0));
            let frac = if t == 0 {
                0.0
            } else {
                (d as f64 / t as f64) as f32
            };
            let cancelling = self.run.as_ref().is_some_and(|r| r.cancelling);
            column(vec![])
                .gap(M)
                .push(progress(frac).label(progress_text(d, t)).el())
                .push(
                    secondary(
                        if cancelling { "Stopping…" } else { "Cancel" },
                        Msg::CancelJob,
                    )
                    .el(),
                )
                .el()
        } else if st == Status::Installed {
            secondary("Remove", Msg::AskRemove(id.into())).el()
        } else {
            let lab = if retry {
                "Retry"
            } else {
                match st {
                    Status::Changed => "Update",
                    Status::Incomplete => "Repair",
                    _ => "Download",
                }
            };
            primary(lab, Msg::Install(id.into())).el()
        };
        col.push(padding(Insets::new(0, 0, XL, 0), action).el())
            .el()
    }

    fn view_confirm(&mut self, id: &str) -> El<Msg> {
        let name = self
            .catalogue
            .family(id)
            .map(|f| f.name.clone())
            .unwrap_or_default();
        let dir = self.installer.fonts_dir.display().to_string();
        column(vec![])
            .gap(L)
            .padding(Insets::new(XL, MARGIN, XL, MARGIN))
            .push(label(format!("Remove {name}?"), HEADLINE).lines(2).el())
            .push(label(format!("Its files are deleted from {dir}. If you are reading with it, the reader goes back to Literata."), BODY).lines(5).el())
            .spacer()
            .push(primary("Remove", Msg::ConfirmRemove(id.into())).el())
            .push(secondary("Cancel", Msg::Back).el())
            .el()
    }

    fn view_wifi(&mut self) -> El<Msg> {
        match self.screen {
            Screen::WifiOff => {
                let mut c = column(vec![])
                    .gap(L)
                    .padding(Insets::new(XL, MARGIN, XL, MARGIN))
                    .push(label("Wi-Fi is off.", HEADLINE).el())
                    .push(
                        label("Fonts are downloaded over Wi-Fi.", BODY)
                            .lines(2)
                            .el(),
                    )
                    .push(
                        label(
                            "To choose a network, go to Rosie's Settings > Wi-Fi.",
                            CAPTION,
                        )
                        .lines(3)
                        .el(),
                    );
                if let Some(n) = &self.wifi_note {
                    c = c.push(label(n.clone(), BODY).lines(3).el());
                }
                c.spacer()
                    .push(primary("Turn on Wi-Fi", Msg::TurnOnWifi).el())
                    .push(secondary("Cancel", Msg::Back).el())
                    .gap(L)
                    .el()
            }
            Screen::Connecting => column(vec![])
                .gap(L)
                .padding(Insets::new(XL, MARGIN, XL, MARGIN))
                .push(label("Connecting…", HEADLINE).el())
                .push(label("This can take a few seconds.", BODY).el())
                .spacer()
                .push(secondary("Cancel", Msg::Back).el())
                .el(),
            _ => column(vec![])
                .gap(L)
                .padding(Insets::new(XL, MARGIN, XL, MARGIN))
                .push(
                    label(
                        "Not connected to a network. Choose one in Rosie's Settings > Wi-Fi.",
                        HEADLINE,
                    )
                    .lines(4)
                    .el(),
                )
                .spacer()
                .push(primary("Retry", Msg::Retry).el())
                .push(secondary("Cancel", Msg::Back).el())
                .el(),
        }
    }

    // ---------------------------------------------------------------- demo

    /// Seeded state without networking, for screenshots. Scenes: list, list-world, detail,
    /// installed, progress, offline, error-space, remove-confirm.
    pub fn demo(env: &AppEnv, scene: &str) -> Fonts {
        let mut cat = crate::catalog::builtin();
        if cat.families.len() < 3 {
            cat = demo_catalogue();
        }
        let installer = Installer::new(&env.books, &env.data);
        let mut a = Fonts::with_catalogue(
            env,
            cat,
            installer,
            Arc::new(OfflineTransport),
            String::new(),
        );
        let ids: Vec<String> = a.catalogue.families.iter().map(|f| f.id.clone()).collect();
        let first = ids[0].clone();
        match scene {
            "list" | "list-world" => {
                a.statuses.insert(ids[1].clone(), Status::Installed);
                a.statuses.insert(ids[2].clone(), Status::Changed);
                a.statuses.insert(ids[3].clone(), Status::Incomplete);
                a.fake = Some(FakeProgress {
                    id: ids[4].clone(),
                    done: 4_100_000,
                    total: 12_700_000,
                });
                a.list_notice = Some("The list is up to date.".into());
                if scene == "list-world" {
                    a.filter = Category::ALL.len();
                }
            }
            "detail" => a.screen = Screen::Detail(first),
            "installed" => {
                a.demo_install(env, &first);
                a.screen = Screen::Detail(first);
            }
            "progress" => {
                let total = a
                    .catalogue
                    .family(&first)
                    .map(|f| f.total_size())
                    .unwrap_or(12_700_000)
                    .max(10_000_000);
                a.fake = Some(FakeProgress {
                    id: first.clone(),
                    done: total / 4,
                    total,
                });
                a.screen = Screen::Detail(first);
            }
            "offline" => {
                a.pending = Some(Pending::Install(first));
                a.screen = Screen::WifiOff;
            }
            "error-space" => {
                a.note = Some((
                    first.clone(),
                    InstallError::LowStorage {
                        need: 14_200_000,
                        free: 3_100_000,
                    }
                    .message(),
                    true,
                ));
                a.screen = Screen::Detail(first);
            }
            "remove-confirm" => {
                a.statuses.insert(first.clone(), Status::Installed);
                a.screen = Screen::Confirm(first);
            }
            _ => {}
        }
        a
    }

    /// Demo: pretend `id` is installed by copying any TTF found on this computer to its file name.
    fn demo_install(&mut self, _env: &AppEnv, id: &str) {
        let Some(f) = self.catalogue.family(id).cloned() else {
            return;
        };
        self.statuses.insert(id.to_string(), Status::Installed);
        let Some(dst) = self.regular_path(&f) else {
            return;
        };
        let candidates = [
            "../../../rosie/assets/fonts/Bitter-Regular.ttf",
            "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSerif.ttf",
        ];
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for c in candidates {
            let p = base.join(c);
            if p.exists() {
                let _ = std::fs::create_dir_all(&self.installer.fonts_dir);
                let _ = std::fs::copy(p, dst);
                return;
            }
        }
    }
}

/// A line of text in the family's own script, if the catalogue has one.
fn family_sample(f: &Family) -> Option<String> {
    f.sample.clone().filter(|s| !s.trim().is_empty())
}

/// Demo transport: nothing is reachable.
struct OfflineTransport;

impl Transport for OfflineTransport {
    fn get(&self, _url: &str, _from: u64) -> Result<crate::net::Response, NetError> {
        Err(NetError::Offline)
    }
}

fn demo_catalogue() -> Catalogue {
    use serde_json::json;
    let fam = |id: &str, name: &str, cat: &str, scripts: Vec<&str>| {
        json!({"id":id,"name":name,"category":cat,"scripts":scripts,"designer":"Demo Designer","description":"A demonstration family.",
          "licence":"OFL-1.1","homepage":"https://example.org",
          "licence_file":{"file":format!("{name}-LICENSE.txt"),"url":"https://example.org/l","sha256":"0".repeat(64),"size":4400},
          "files":[{"face":"regular","file":format!("{name}-Regular.ttf"),"url":"https://example.org/r","sha256":"0".repeat(64),"size":3_100_000},
                   {"face":"bold","file":format!("{name}-Bold.ttf"),"url":"https://example.org/b","sha256":"0".repeat(64),"size":3_200_000}]})
    };
    let list = vec![
        fam("andada", "Andada Pro", "serif", vec!["latin", "cyrillic"]),
        fam("charis", "Charis SIL", "serif", vec!["latin"]),
        fam("fira-sans", "Fira Sans", "sans", vec!["latin", "greek"]),
        fam("zilla", "Zilla Slab", "slab", vec!["latin"]),
        fam("plex-mono", "IBM Plex Mono", "mono", vec!["latin"]),
        fam("lexend", "Lexend", "accessible", vec!["latin"]),
        fam("noto-hebrew", "Noto Serif Hebrew", "world", vec!["hebrew"]),
    ];
    let doc = json!({"format":1,"version":1,"generated":"","families":list});
    crate::catalog::parse(doc.to_string().as_bytes()).expect("demo catalogue")
}

impl RosieApp for Fonts {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        let (title, body) = match self.screen.clone() {
            Screen::List => ("Fonts".to_string(), self.view_list()),
            Screen::Detail(id) => {
                let name = self
                    .catalogue
                    .family(&id)
                    .map(|f| f.name.clone())
                    .unwrap_or_else(|| "Fonts".into());
                (name, self.view_detail(&id))
            }
            Screen::Confirm(_) => {
                let Screen::Confirm(id) = self.screen.clone() else {
                    unreachable!()
                };
                ("Remove font".into(), self.view_confirm(&id))
            }
            Screen::WifiOff | Screen::NoNetwork | Screen::Connecting => {
                ("Wi-Fi".into(), self.view_wifi())
            }
        };
        let close = if self.screen == Screen::List {
            Msg::Close
        } else {
            Msg::Back
        };
        app_frame(cx, &title, close, body)
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        match msg {
            Msg::Close => {
                if let Some(r) = &self.run {
                    r.job.cancel();
                }
                Flow::Exit(0)
            }
            Msg::Poll => match self.redraw.take() {
                Some(c) => Flow::Redraw(c),
                None => Flow::Stay,
            },
            Msg::Page(d) => {
                self.page = (self.page as i32 + d).max(0) as usize;
                Flow::Redraw(Change::Content)
            }
            Msg::Filter(i) => {
                self.filter = i;
                self.page = 0;
                Flow::Redraw(Change::Content)
            }
            Msg::Open(id) => {
                if self.note.as_ref().is_some_and(|n| n.0 != id) {
                    self.note = None;
                }
                if matches!(self.status(&id), Status::Installed | Status::Changed) {
                    self.sample_image(&id);
                }
                self.goto(Screen::Detail(id))
            }
            Msg::Install(id) => {
                if self.busy() {
                    self.note =
                        Some((id, "Wait for the current download to finish.".into(), false));
                    return Flow::Redraw(Change::Content);
                }
                self.begin(Pending::Install(id), cx)
            }
            Msg::Refresh => {
                if self.busy() {
                    self.list_notice = Some("Wait for the current download to finish.".into());
                    return Flow::Redraw(Change::Content);
                }
                self.begin(Pending::Refresh, cx)
            }
            Msg::AskRemove(id) => self.goto(Screen::Confirm(id)),
            Msg::ConfirmRemove(id) => {
                if self.busy() {
                    self.note = Some((
                        id.clone(),
                        "Wait for the current download to finish.".into(),
                        false,
                    ));
                    return self.goto(Screen::Detail(id));
                }
                let Some(f) = self.catalogue.family(&id).cloned() else {
                    return self.goto(Screen::List);
                };
                let job = Job::start_remove(self.installer.clone(), f);
                self.run = Some(Running {
                    job,
                    kind: Kind::Remove(id.clone()),
                    cancelling: false,
                    drawn: 0.0,
                    since_draw: Duration::ZERO,
                });
                self.goto(Screen::Detail(id))
            }
            Msg::CancelJob => {
                self.cancel_job();
                Flow::Redraw(Change::Content)
            }
            Msg::TurnOnWifi => match cx.platform_mut().wifi.as_mut() {
                None => {
                    self.wifi_note = Some("Wi-Fi is not available on this device.".into());
                    Flow::Redraw(Change::Content)
                }
                Some(w) => match w.set_enabled(true) {
                    Ok(()) => {
                        self.wait_ticks = 0;
                        self.goto(Screen::Connecting)
                    }
                    Err(_) => {
                        self.wifi_note = Some("Wi-Fi could not be turned on.".into());
                        Flow::Redraw(Change::Content)
                    }
                },
            },
            Msg::Retry => match self.pending.take() {
                Some(p) => self.begin(p, cx),
                None => self.goto(Screen::List),
            },
            Msg::Back => match self.screen.clone() {
                Screen::List => {
                    if let Some(r) = &self.run {
                        r.job.cancel();
                    }
                    Flow::Exit(0)
                }
                Screen::Detail(_) => self.goto(Screen::List),
                Screen::Confirm(id) => self.goto(Screen::Detail(id)),
                Screen::WifiOff | Screen::NoNetwork | Screen::Connecting => {
                    let back = match self.pending.take() {
                        Some(Pending::Install(id)) => Screen::Detail(id),
                        _ => Screen::List,
                    };
                    self.goto(back)
                }
            },
        }
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        match key {
            Key::PageForward if self.screen == Screen::List => Some(Msg::Page(1)),
            Key::PageBack if self.screen == Screen::List => Some(Msg::Page(-1)),
            Key::Back => Some(Msg::Back),
            // Home exits, but a running download is stopped first (partials are kept).
            Key::Home => Some(Msg::Close),
            _ => None,
        }
    }

    fn tick(&mut self, cx: &mut Ctx) -> Option<Msg> {
        // Waiting for Wi-Fi after "Turn on Wi-Fi".
        if self.screen == Screen::Connecting {
            self.wait_ticks += 1;
            let state = cx
                .platform_mut()
                .wifi
                .as_mut()
                .and_then(|w| w.status().ok())
                .map(|s| s.state);
            match state {
                Some(WifiState::Connected) => {
                    if let Some(p) = self.pending.take() {
                        let f = self.start(p);
                        if let Flow::Redraw(c) = f {
                            self.redraw = Some(c);
                        }
                        return Some(Msg::Poll);
                    }
                }
                Some(WifiState::Failed(_)) | None => {
                    self.redraw = Some(Change::Screen);
                    self.screen = Screen::NoNetwork;
                    return Some(Msg::Poll);
                }
                _ => {}
            }
            if self.wait_ticks >= WIFI_WAIT_TICKS {
                self.screen = Screen::NoNetwork;
                self.redraw = Some(Change::Screen);
                return Some(Msg::Poll);
            }
        }
        let Some(r) = &mut self.run else { return None };
        if self.join_in_tick {
            let t = std::time::Instant::now();
            while !r.job.is_finished() && t.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        if r.job.is_finished() {
            self.finish();
            self.redraw = Some(Change::Screen);
            return Some(Msg::Poll);
        }
        r.since_draw += TICK;
        let (done, total) = {
            let s = r.job.snapshot();
            (s.done, s.total)
        };
        if matches!(r.kind, Kind::Install(_)) && total > 0 {
            let frac = (done as f64 / total as f64) as f32;
            if should_redraw(r.drawn, frac, r.since_draw)
                && matches!(self.screen, Screen::List | Screen::Detail(_))
            {
                r.drawn = frac;
                r.since_draw = Duration::ZERO;
                self.redraw = Some(Change::Content);
                return Some(Msg::Poll);
            }
        }
        None
    }

    fn tick_every(&self) -> Option<Duration> {
        Some(TICK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redraw_throttle() {
        let s = Duration::from_secs;
        assert!(!should_redraw(0.0, 0.50, s(1)), "too soon");
        assert!(!should_redraw(0.50, 0.53, s(10)), "moved less than 5 %");
        assert!(should_redraw(0.50, 0.55, s(2)));
        assert!(should_redraw(0.0, 1.0, s(3)));
        assert!(!should_redraw(0.4, 0.4, s(60)));
    }

    #[test]
    fn progress_texts() {
        assert_eq!(progress_text(3_250_000, 13_300_000), "3.1 of 12.7 MB");
        assert_eq!(progress_text(300_000, 3_000_000), "293 KB of 2.9 MB");
        assert_eq!(progress_text(0, 0), "0 of 0 B");
    }

    #[test]
    fn licences() {
        assert_eq!(licence_name("OFL-1.1"), "SIL Open Font License 1.1");
        assert_eq!(licence_name("Apache-2.0"), "Apache License 2.0");
        assert_eq!(licence_name("UFL-1.0"), "Ubuntu Font Licence 1.0");
        assert_eq!(licence_name("GPL-3.0"), "GPL-3.0");
    }

    #[test]
    fn fits() {
        assert_eq!(fit(400, 100, 200, 100), (200, 50));
        assert_eq!(fit(100, 400, 200, 100), (25, 100));
        assert_eq!(fit(50, 20, 200, 100), (50, 20));
    }

    #[test]
    fn rows_and_facts() {
        let c = demo_catalogue();
        let f = &c.families[0];
        assert_eq!(row_subtitle(f), "Serif · 2 styles · 6.0 MB");
        assert_eq!(styles_text(f), "Regular, Bold");
        assert_eq!(scripts_text(f), "Latin, Cyrillic");
    }
}
