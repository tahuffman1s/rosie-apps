//! The Files app on the Rosie SDK. State and actions live in [`FilesApp`]; `view` only reads it.

use crate::classify::{rosie_format_ext, FileClass};
use crate::clipboard::{ClipMode, Clipboard};
use crate::listing::{human_size, list_dir, Entry, SortKey, SortSpec};
use crate::op::{CancelToken, ConflictPolicy, Operation, Plan, Report};
use crate::roots::{space, Roots};
use rosie_app::rosie_platform::storage::{self, Medium};
use rosie_app::rosie_platform::{nav_key, Key};
use rosie_app::rosie_ui::gesture::Dir;
use rosie_app::rosie_ui::icons::Icon;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, AppEnv, Ctx, Flow, RosieApp, TypedKey};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

const PER_PAGE: usize = 9;

/// A named Heroicon, or `fallback` if this Rosie does not have it.
fn hero(name: &str, fallback: Icon) -> Icon {
    Icon::named(name).unwrap_or(fallback)
}

/// Internal storage root: `ROSIE_BOOKS` (in the sim, when unset: `<ROSIE_SIM_ROOT>/books`).
pub fn internal_root(env: &AppEnv) -> PathBuf {
    match (&env.sim_root, env.books == Path::new("/mnt/ext1")) {
        (Some(r), true) => r.join("books"),
        _ => env.books.clone(),
    }
}

/// Other storage, asked again whenever the roots screen shows: what
/// `rosie_platform::storage::mounts()` reports besides the internal volume (SD card, USB
/// stick); in the sim, `<ROSIE_SIM_ROOT>/sd` when it exists.
pub fn extra_roots(env: &AppEnv) -> Box<dyn Fn() -> Vec<(String, PathBuf)>> {
    let internal = internal_root(env);
    match env.sim_root.clone() {
        Some(r) => Box::new(move || {
            let sd = r.join("sd");
            if sd.is_dir() {
                vec![("SD card".to_string(), sd)]
            } else {
                vec![]
            }
        }),
        None => Box::new(move || {
            storage::mounts()
                .into_iter()
                .filter(|m| m.path != internal)
                .map(|m| {
                    let l = match m.medium {
                        Medium::Sd => "SD card",
                        Medium::Usb => "USB drive",
                        _ => "Storage",
                    };
                    (l.to_string(), m.path)
                })
                .collect()
        }),
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    Close,
    OpenRoot(usize),
    Up,
    Tap(usize),
    Long(usize),
    Page(i32),
    SelectToggle,
    Copy,
    Cut,
    Delete,
    RenameStart,
    NewFolder,
    Paste,
    Sort,
    Key(KeyPress),
    /// USB keyboards attached: the on-screen keyboard hides while there is one.
    Keyboards(u8),
    Policy(usize),
    Confirm,
    Back,
    Ok,
    OpenInRosie,
    Poll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptKind {
    Rename,
    Mkdir,
}

enum Screen {
    Roots,
    Browse,
    Details(Entry),
    Prompt {
        kind: PromptKind,
        text: String,
        target: PathBuf,
    },
    Confirm {
        plan: Plan,
        label: &'static str,
        paste: bool,
    },
    Progress,
    Notice(String),
}

struct Running {
    progress: Arc<Mutex<crate::op::Progress>>,
    done: Arc<Mutex<Option<Report>>>,
    cancel: CancelToken,
    paste: bool,
}

pub struct FilesApp {
    roots: Roots,
    screen: Screen,
    dir: Option<PathBuf>,
    entries: Vec<Entry>,
    page: usize,
    sort: SortSpec,
    selecting: bool,
    selected: Vec<PathBuf>,
    clip: Clipboard,
    kb: KeyboardState,
    hw: bool,
    run: Option<Running>,
    internal: PathBuf,
    extra: Box<dyn Fn() -> Vec<(String, PathBuf)>>,
    note: Option<String>,
}

impl FilesApp {
    /// `internal` is the books root; `extra` lists other mounted storage (see [`extra_roots`]).
    pub fn new(internal: PathBuf, extra: Box<dyn Fn() -> Vec<(String, PathBuf)>>) -> Self {
        let mut app = FilesApp {
            roots: Roots::default(),
            screen: Screen::Roots,
            dir: None,
            entries: vec![],
            page: 0,
            sort: SortSpec::default(),
            selecting: false,
            selected: vec![],
            clip: Clipboard::new(),
            kb: KeyboardState::default(),
            hw: false,
            run: None,
            internal,
            extra,
            note: None,
        };
        app.refresh_roots();
        app
    }

    pub fn from_env(env: &AppEnv) -> Self {
        Self::new(internal_root(env), extra_roots(env))
    }

    /// Re-read the mounts: an SD card may have come or gone.
    fn refresh_roots(&mut self) {
        let mut v = vec![("Internal storage".to_string(), self.internal.clone())];
        v.extend((self.extra)());
        self.roots = Roots::new(v);
    }

    fn go_roots(&mut self) {
        self.refresh_roots();
        self.dir = None;
        self.screen = Screen::Roots;
    }

    fn load(&mut self, dir: PathBuf) {
        match list_dir(&dir, self.sort, false) {
            Ok(e) => {
                self.entries = e;
                self.dir = Some(dir);
                self.page = 0;
                self.selecting = false;
                self.selected.clear();
                self.screen = Screen::Browse;
            }
            Err(e) => self.screen = Screen::Notice(format!("Cannot open folder: {e}")),
        }
    }

    fn reload(&mut self) {
        if let Some(d) = self.dir.clone() {
            let page = self.page;
            self.load(d);
            self.page = page.min(self.pages() - 1);
        }
    }

    fn pages(&self) -> usize {
        page_range(self.entries.len(), PER_PAGE, 0).1
    }

    fn selection_or_error(&self) -> Vec<PathBuf> {
        self.selected.clone()
    }

    fn start_plan(&mut self, op: Operation, label: &'static str, paste: bool) {
        match Plan::new(&self.roots, op, ConflictPolicy::Skip) {
            Ok(plan) => self.screen = Screen::Confirm { plan, label, paste },
            Err(e) => self.screen = Screen::Notice(e.to_string()),
        }
    }

    fn start_run(&mut self, plan: Plan, paste: bool) {
        let progress = Arc::new(Mutex::new(crate::op::Progress::default()));
        let done = Arc::new(Mutex::new(None));
        let cancel = CancelToken::new();
        {
            let (p, d, c) = (progress.clone(), done.clone(), cancel.clone());
            std::thread::spawn(move || {
                let r = plan.execute(&mut |pr| *p.lock().unwrap() = pr.clone(), &c);
                *d.lock().unwrap() = Some(r);
            });
        }
        self.run = Some(Running {
            progress,
            done,
            cancel,
            paste,
        });
        // Quick operations finish before the progress view is ever needed.
        for _ in 0..80 {
            if self.run_done() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.screen = Screen::Progress;
        self.finish_if_done();
    }

    fn run_done(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(|r| r.done.lock().unwrap().is_some())
    }

    fn finish_if_done(&mut self) {
        if !self.run_done() {
            return;
        }
        let run = self.run.take().unwrap();
        let report = run.done.lock().unwrap().take().unwrap();
        if run.paste {
            self.clip.finished(&report);
        }
        self.reload();
        let mut s = if report.cancelled {
            "Cancelled.".to_string()
        } else {
            "Done.".to_string()
        };
        s += &format!(
            " {} file{}, {}.",
            report.files,
            if report.files == 1 { "" } else { "s" },
            human_size(report.bytes)
        );
        if report.skipped > 0 {
            s += &format!(" {} skipped.", report.skipped);
        }
        for (p, e) in report.errors.iter().take(3) {
            s += &format!(
                "\n{}: {e}",
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            );
        }
        if report.errors.len() > 3 {
            s += &format!("\n and {} more errors", report.errors.len() - 3);
        }
        self.screen = Screen::Notice(s);
    }

    fn up(&mut self) {
        let parent = self.dir.as_ref().and_then(|d| self.roots.parent(d));
        match parent {
            Some(p) => self.load(p),
            None => self.go_roots(),
        }
    }

    fn back(&mut self) {
        match &self.screen {
            Screen::Roots => {}
            Screen::Browse => {
                if self.selecting {
                    self.selecting = false;
                    self.selected.clear();
                } else {
                    self.up()
                }
            }
            Screen::Progress => {
                if let Some(r) = &self.run {
                    r.cancel.cancel();
                }
            }
            _ if self.dir.is_none() => self.go_roots(),
            _ => self.screen = Screen::Browse,
        }
    }

    fn toggle(&mut self, i: usize) {
        if let Some(e) = self.entries.get(i) {
            let p = e.path.clone();
            if let Some(k) = self.selected.iter().position(|s| *s == p) {
                self.selected.remove(k);
            } else {
                self.selected.push(p);
            }
        }
    }

    fn submit_prompt(&mut self) {
        let Screen::Prompt { kind, text, target } =
            std::mem::replace(&mut self.screen, Screen::Browse)
        else {
            return;
        };
        let name = text.trim().to_string();
        let op = match kind {
            PromptKind::Rename => Operation::Rename {
                source: target,
                new_name: name,
            },
            PromptKind::Mkdir => Operation::Mkdir {
                parent: target,
                name,
            },
        };
        match Plan::new(&self.roots, op, ConflictPolicy::Skip) {
            Ok(plan) => {
                let r = plan.execute(&mut |_| {}, &CancelToken::new());
                self.reload();
                if let Some((_, e)) = r.errors.first() {
                    self.screen = Screen::Notice(e.clone());
                }
            }
            Err(e) => self.screen = Screen::Notice(e.to_string()),
        }
    }

    fn sort_label(&self) -> String {
        let k = match self.sort.key {
            SortKey::Name => "Name",
            SortKey::Size => "Size",
            SortKey::Date => "Date",
        };
        format!("{k} {}", if self.sort.descending { "v" } else { "^" })
    }

    fn cycle_sort(&mut self) {
        self.sort = match (self.sort.key, self.sort.descending) {
            (SortKey::Name, false) => SortSpec {
                key: SortKey::Name,
                descending: true,
            },
            (SortKey::Name, true) => SortSpec {
                key: SortKey::Size,
                descending: false,
            },
            (SortKey::Size, false) => SortSpec {
                key: SortKey::Size,
                descending: true,
            },
            (SortKey::Size, true) => SortSpec {
                key: SortKey::Date,
                descending: true,
            },
            (SortKey::Date, true) => SortSpec {
                key: SortKey::Date,
                descending: false,
            },
            (SortKey::Date, false) => SortSpec::default(),
        };
        self.reload();
    }

    // ------------------------------------------------------------ views

    fn view_roots(&self) -> El<Msg> {
        let mut col = column(vec![]).padding(Insets::xy(0, S));
        for (i, r) in self.roots.all().iter().enumerate() {
            let present = r.path.is_dir();
            let sub = match (present, space(&r.path)) {
                (true, Ok(s)) => format!(
                    "{} free of {}",
                    human_size(s.available),
                    human_size(s.total)
                ),
                (true, Err(_)) => "Space unknown".into(),
                _ => "Not present".into(),
            };
            let mut row = list_row(&r.label)
                .no_divider()
                .title_style(HEADLINE)
                .subtitle(sub)
                .leading(icon(hero("folder", Icon::Library)).el());
            if present {
                row = row.trailing(Trailing::Chevron).on_tap(Msg::OpenRoot(i));
            }
            col = col.push(row.el());
            if let (true, Ok(s)) = (present, space(&r.path)) {
                let f = s.used_fraction();
                col = col.push(
                    padding(
                        Insets::new(0, MARGIN, L, MARGIN),
                        progress(f)
                            .label(format!("{}% used", (f * 100.0).round() as u32))
                            .el(),
                    )
                    .el(),
                );
            }
        }
        if self.roots.all().len() == 1 {
            col = col.push(
                padding(
                    Insets::xy(MARGIN, L),
                    label("No SD card or USB drive is mounted.", CAPTION).el(),
                )
                .el(),
            );
        }
        col.el()
    }

    fn title(&self) -> String {
        let Some(d) = &self.dir else {
            return "Files".into();
        };
        match self.roots.root_of(d) {
            Some(r) if r.path == *d => r.label.clone(),
            _ => d
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }

    fn view_browse(&self) -> El<Msg> {
        let top = if self.selecting {
            row(vec![])
                .gap(S)
                .cross(Cross::Center)
                .padding(Insets::xy(MARGIN, S))
                .flex(
                    1,
                    label(format!("{} selected", self.selected.len()), TITLE).el(),
                )
                .push(quiet("Done", Msg::SelectToggle).el())
        } else {
            row(vec![icon_button(Icon::Back, Msg::Up).el()])
                .gap(S)
                .cross(Cross::Center)
                .padding(Insets::new(S, MARGIN, S, MARGIN - S))
                .flex(1, label(self.title(), TITLE).lines(1).el())
                .push(quiet("Select", Msg::SelectToggle).el())
        };

        let (range, pages) = page_range(self.entries.len(), PER_PAGE, self.page);
        let content: El<Msg> = if self.entries.is_empty() {
            center(label("This folder is empty.", BODY.color(INK_2)).el()).el()
        } else {
            let mut list = column(vec![]);
            let n = range.len();
            for (k, i) in range.clone().enumerate() {
                let e = &self.entries[i];
                let sub = if e.is_dir() {
                    "Folder".to_string()
                } else {
                    let mut s = human_size(e.size);
                    if let Some(m) = e.modified {
                        s += &format!("   {}", fmt_date(m));
                    }
                    s
                };
                let sub = if self.clip.is_cut(&e.path) {
                    format!("{sub}   (cut)")
                } else {
                    sub
                };
                let ic = match (e.kind, e.class) {
                    (crate::listing::EntryKind::Dir, _) => hero("folder", Icon::Library),
                    (_, FileClass::Book) => Icon::Book,
                    (_, FileClass::Image) => hero("photo", Icon::Grid),
                    (_, FileClass::Text) => hero("document-text", Icon::List),
                    _ => hero("document", Icon::More),
                };
                let sel = self.selected.contains(&e.path);
                let mut r = list_row(&e.name)
                    .subtitle(sub)
                    .leading(icon(ic).el())
                    .on_tap(if self.selecting {
                        Msg::Long(i)
                    } else {
                        Msg::Tap(i)
                    });
                r = if self.selecting {
                    r.trailing(Trailing::Toggle(sel))
                } else if e.is_dir() {
                    r.trailing(Trailing::Chevron)
                } else {
                    r
                };
                if k + 1 == n {
                    r = r.no_divider();
                }
                list = list.push(
                    tappable(
                        r.el(),
                        if self.selecting {
                            Msg::Long(i)
                        } else {
                            Msg::Tap(i)
                        },
                    )
                    .on_long(Msg::Long(i))
                    .el(),
                );
            }
            list.el()
        };

        let bar = if self.selecting {
            let mut r = row(vec![]).gap(S);
            r = r
                .flex(1, secondary("Copy", Msg::Copy).el())
                .flex(1, secondary("Cut", Msg::Cut).el());
            if self.selected.len() == 1 {
                r = r.flex(1, secondary("Rename", Msg::RenameStart).el());
            }
            r.flex(1, secondary("Delete", Msg::Delete).el())
        } else {
            let mut r = row(vec![])
                .gap(S)
                .flex(1, secondary("New folder", Msg::NewFolder).el());
            if !self.clip.is_empty() {
                r = r.flex(
                    1,
                    primary(format!("Paste ({})", self.clip.paths().len()), Msg::Paste).el(),
                );
            }
            r.flex(1, secondary(self.sort_label(), Msg::Sort).el())
        };

        let mut body = column(vec![top.el()]).flex(1, content);
        if pages > 1 {
            body = body.push(
                padding(
                    Insets::xy(MARGIN, 0),
                    pager(self.page.min(pages - 1), pages, Msg::Page(-1), Msg::Page(1)).el(),
                )
                .el(),
            );
        }
        body = body.push(padding(Insets::new(S, MARGIN, L, MARGIN), bar.el()).el());
        body.el()
    }

    fn view_details(&self, e: &Entry) -> El<Msg> {
        let mut col = column(vec![
            label(&e.name, HEADLINE).lines(2).el(),
            label(
                format!(
                    "{}   {}",
                    human_size(e.size),
                    e.modified.map(fmt_date).unwrap_or_default()
                ),
                BODY.color(INK_2),
            )
            .el(),
            label(format!("Type: {}", class_name(e.class)), BODY.color(INK_2)).el(),
        ])
        .gap(M)
        .padding(Insets::xy(MARGIN, L));
        if rosie_format_ext(&e.path) {
            col = col.push(primary("Open in Rosie", Msg::OpenInRosie).el());
            col = col.push(
                label(
                    self.note
                        .clone()
                        .unwrap_or_else(|| "Rosie opens it and this app closes.".into()),
                    CAPTION,
                )
                .lines(3)
                .el(),
            );
        }
        col = col.spacer().push(secondary("Back", Msg::Back).el());
        col.el()
    }

    fn view_prompt(&self, kind: PromptKind, text: &str) -> El<Msg> {
        let (hint, enter) = match kind {
            PromptKind::Rename => ("New name", "Rename"),
            PromptKind::Mkdir => ("Folder name", "Create"),
        };
        let top = row(vec![])
            .gap(S)
            .cross(Cross::Center)
            .padding((S, MARGIN, S, MARGIN))
            .flex(1, text_field::<Msg>(text, hint).focused(true).el())
            .push(quiet("Cancel", Msg::Back).el());
        let col = column(vec![top.el()]).spacer();
        if self.hw {
            col.el()
        } else {
            col.push(keyboard(self.kb, Msg::Key).enter_label(enter).el())
                .el()
        }
    }

    /// Root paths in a description become the root's label.
    fn pretty(&self, line: &str) -> String {
        let mut s = line.to_string();
        for r in self.roots.all() {
            s = s.replace(&r.path.display().to_string(), &r.label);
        }
        s
    }

    fn view_confirm(&self, plan: &Plan, label_: &'static str) -> El<Msg> {
        let mut col = column(vec![]).gap(L).padding(Insets::xy(MARGIN, XXL));
        for (i, l) in plan.describe().into_iter().enumerate() {
            let l = self.pretty(&l);
            col = col.push(label(l, if i == 0 { HEADLINE } else { BODY }).lines(4).el());
        }
        if !plan.conflicts.is_empty() {
            let sel = match plan.policy {
                ConflictPolicy::Skip => 0,
                ConflictPolicy::Overwrite => 1,
                ConflictPolicy::Rename => 2,
            };
            col = col.push(label("When a name already exists:", CAPTION).el());
            col = col.push(
                segmented(
                    vec!["Skip".into(), "Overwrite".into(), "Keep both".into()],
                    sel,
                    Msg::Policy,
                )
                .el(),
            );
        }
        col = col.spacer();
        col = col.push(
            row(vec![])
                .gap(S)
                .flex(1, secondary("Cancel", Msg::Back).el())
                .flex(1, primary(label_, Msg::Confirm).el())
                .el(),
        );
        col.el()
    }

    fn view_progress(&self) -> El<Msg> {
        let p = self
            .run
            .as_ref()
            .map(|r| r.progress.lock().unwrap().clone())
            .unwrap_or_default();
        view_progress_of(&p)
    }
}

fn view_progress_of(p: &crate::op::Progress) -> El<Msg> {
    let f = if p.bytes_total == 0 {
        0.0
    } else {
        p.bytes_done as f32 / p.bytes_total as f32
    };
    let cur = p
        .current
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    column(vec![
        label("Working...", HEADLINE).el(),
        label(cur, BODY).lines(2).el(),
        progress(f)
            .label(format!("{}%", (f * 100.0).round() as u32))
            .el(),
        label(
            format!(
                "{} of {} files, {} of {}",
                p.files_done,
                p.files_total,
                human_size(p.bytes_done),
                human_size(p.bytes_total)
            ),
            CAPTION,
        )
        .el(),
    ])
    .gap(L)
    .padding(Insets::xy(MARGIN, XXL))
    .spacer()
    .push(secondary("Cancel", Msg::Back).el())
    .el()
}

fn class_name(c: FileClass) -> &'static str {
    match c {
        FileClass::Book => "Book",
        FileClass::Image => "Image",
        FileClass::Text => "Text",
        FileClass::Other => "File",
    }
}

/// YYYY-MM-DD (UTC).
pub fn fmt_date(t: SystemTime) -> String {
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let z = secs.div_euclid(86400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

impl RosieApp for FilesApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        let (title, body) = match &self.screen {
            Screen::Roots => ("Files".to_string(), self.view_roots()),
            Screen::Browse => ("Files".to_string(), self.view_browse()),
            Screen::Details(e) => ("Details".to_string(), self.view_details(e)),
            Screen::Prompt { kind, text, .. } => (
                if *kind == PromptKind::Rename {
                    "Rename"
                } else {
                    "New folder"
                }
                .to_string(),
                self.view_prompt(*kind, text),
            ),
            Screen::Confirm { plan, label, .. } => {
                ("Confirm".to_string(), self.view_confirm(plan, label))
            }
            Screen::Progress => ("Working".to_string(), self.view_progress()),
            Screen::Notice(s) => (
                "Files".to_string(),
                column(vec![label(s.clone(), BODY).lines(8).el()])
                    .padding(Insets::xy(MARGIN, XXL))
                    .spacer()
                    .push(primary("OK", Msg::Ok).el())
                    .el(),
            ),
        };
        app_frame(cx, &title, Msg::Close, body)
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        let content = Flow::Redraw(Change::Content);
        let screen = Flow::Redraw(Change::Screen);
        match msg {
            Msg::Close => return Flow::Exit(0),
            Msg::OpenRoot(i) => {
                if let Some(r) = self.roots.all().get(i) {
                    self.load(r.path.clone());
                }
                return screen;
            }
            Msg::Up => {
                self.up();
                return screen;
            }
            Msg::Tap(i) => {
                let Some(e) = self.entries.get(i).cloned() else {
                    return Flow::Stay;
                };
                if e.is_dir() {
                    self.load(e.path);
                } else {
                    self.note = None;
                    self.screen = Screen::Details(e);
                }
                return screen;
            }
            Msg::Long(i) => {
                self.selecting = true;
                self.toggle(i);
                if self.selected.is_empty() {
                    // Toggling the last one off in select mode keeps the mode.
                }
            }
            Msg::Page(d) => {
                let p = (self.page as i32 + d).clamp(0, self.pages() as i32 - 1) as usize;
                if p == self.page {
                    return Flow::Stay;
                }
                self.page = p;
            }
            Msg::SelectToggle => {
                self.selecting = !self.selecting;
                self.selected.clear();
            }
            Msg::Copy | Msg::Cut => {
                let mode = if matches!(msg, Msg::Copy) {
                    ClipMode::Copy
                } else {
                    ClipMode::Cut
                };
                self.clip.set(mode, self.selection_or_error());
                self.selecting = false;
                self.selected.clear();
            }
            Msg::Delete => {
                let sources = self.selection_or_error();
                self.start_plan(Operation::Delete { sources }, "Delete", false);
                return screen;
            }
            Msg::RenameStart => {
                if let [p] = self.selected.as_slice() {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    self.screen = Screen::Prompt {
                        kind: PromptKind::Rename,
                        text: name,
                        target: p.clone(),
                    };
                    self.kb = KeyboardState::default();
                    return screen;
                }
                return Flow::Stay;
            }
            Msg::NewFolder => {
                if let Some(d) = self.dir.clone() {
                    self.screen = Screen::Prompt {
                        kind: PromptKind::Mkdir,
                        text: String::new(),
                        target: d,
                    };
                    self.kb = KeyboardState::default();
                }
                return screen;
            }
            Msg::Paste => {
                let Some(d) = self.dir.clone() else {
                    return Flow::Stay;
                };
                match self.clip.paste(&self.roots, &d, ConflictPolicy::Skip) {
                    Ok(plan) => {
                        let label = if self.clip.mode() == Some(ClipMode::Cut) {
                            "Move"
                        } else {
                            "Copy"
                        };
                        self.screen = Screen::Confirm {
                            plan,
                            label,
                            paste: true,
                        };
                    }
                    Err(e) => self.screen = Screen::Notice(e.to_string()),
                }
                return screen;
            }
            Msg::Sort => self.cycle_sort(),
            Msg::Keyboards(n) => {
                if (n > 0) == self.hw {
                    return Flow::Stay;
                }
                self.hw = n > 0;
                return screen;
            }
            Msg::Key(k) => {
                let mut submit = false;
                if let Screen::Prompt { text, .. } = &mut self.screen {
                    submit = self.kb.apply(k, text) == Some(KeyPress::Enter);
                }
                if submit {
                    self.submit_prompt();
                    return screen;
                }
            }
            Msg::Policy(i) => {
                if let Screen::Confirm { plan, .. } = &mut self.screen {
                    plan.policy = [
                        ConflictPolicy::Skip,
                        ConflictPolicy::Overwrite,
                        ConflictPolicy::Rename,
                    ][i.min(2)];
                }
            }
            Msg::Confirm => {
                if let Screen::Confirm { plan, paste, .. } =
                    std::mem::replace(&mut self.screen, Screen::Progress)
                {
                    self.start_run(plan, paste);
                }
                return screen;
            }
            Msg::Back => {
                self.back();
                if matches!(self.screen, Screen::Progress) {
                    return content;
                }
                return screen;
            }
            Msg::Ok => {
                if self.dir.is_some() {
                    self.screen = Screen::Browse;
                } else {
                    self.go_roots();
                }
                return screen;
            }
            Msg::OpenInRosie => {
                if let Screen::Details(e) = &self.screen {
                    let f = cx.open_in_reader(&e.path);
                    if f != Flow::Stay {
                        return f;
                    }
                    self.note = Some("Could not ask Rosie to open this file.".into());
                }
            }
            Msg::Poll => {
                self.finish_if_done();
                if matches!(self.screen, Screen::Notice(_)) {
                    return screen;
                }
            }
        }
        content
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
        if matches!(self.screen, Screen::Prompt { .. }) {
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

    fn swipe(&mut self, dir: Dir, _cx: &mut Ctx) -> Option<Msg> {
        match dir {
            Dir::Left => Some(Msg::Page(1)),
            Dir::Right => Some(Msg::Page(-1)),
            _ => None,
        }
    }

    fn tick(&mut self, _cx: &mut Ctx) -> Option<Msg> {
        self.run.as_ref().map(|_| Msg::Poll)
    }

    fn tick_every(&self) -> Option<Duration> {
        self.run.as_ref().map(|_| Duration::from_millis(700))
    }
}

/// Entry point of the binary.
pub fn run_app() -> ! {
    let env = AppEnv::from_env();
    rosie_app::run(FilesApp::from_env(&env))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Renders the progress view of a half-done copy to `$CARGO_TARGET_DIR/screens/files-progress.png`.
    #[test]
    fn progress_view_screenshot() {
        use rosie_app::rosie_platform::sim::headless_in;
        let root = std::env::temp_dir().join("rosie-files-progress-test");
        let (p, h) = headless_in(&root);
        let mut app = FilesApp::new("/nonexistent".into(), Box::new(Vec::new));
        app.run = Some(Running {
            progress: Arc::new(Mutex::new(crate::op::Progress {
                bytes_done: 1_400_000,
                bytes_total: 3_600_000,
                files_done: 1,
                files_total: 3,
                current: "Thinking Fast and Slow.pdf".into(),
            })),
            done: Arc::new(Mutex::new(None)),
            cancel: CancelToken::new(),
            paste: true,
        });
        app.screen = Screen::Progress;
        let code = rosie_app::run_with(app, p, AppEnv::from_lookup(|_| None)).unwrap();
        assert_eq!(code, 0);
        let dir = std::path::PathBuf::from(
            std::env::var("CARGO_TARGET_DIR").unwrap_or_else(|_| "target".into()),
        )
        .join("screens");
        std::fs::create_dir_all(&dir).unwrap();
        h.borrow()
            .save_png(&dir.join("files-progress.png"))
            .unwrap();
    }

    #[test]
    fn dates() {
        assert_eq!(fmt_date(SystemTime::UNIX_EPOCH), "1970-01-01");
        assert_eq!(
            fmt_date(SystemTime::UNIX_EPOCH + Duration::from_secs(1_796_774_400)),
            "2026-12-09"
        );
    }

    #[test]
    fn roots_from_env() {
        let env = AppEnv::from_lookup(|k| (k == "ROSIE_SIM_ROOT").then(|| "/s".to_string()));
        assert_eq!(internal_root(&env), PathBuf::from("/s/books"));
        assert!(
            extra_roots(&env)().is_empty(),
            "no sd folder in the sim root"
        );
        let env = AppEnv::from_lookup(|k| (k == "ROSIE_BOOKS").then(|| "/b".to_string()));
        assert_eq!(internal_root(&env), PathBuf::from("/b"));
    }
}
