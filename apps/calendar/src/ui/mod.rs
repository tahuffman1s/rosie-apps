//! The Rosie UI layer: month, week and day views, the event editor, delete
//! confirmation and the reminder banner. All logic lives in the core modules; this
//! file only maps state to widgets and messages to state changes.

pub mod editor;
mod widgets;

use crate::alarms::{DueAlarm, ReminderState};
use crate::civil::{Date, Ndt, Weekday};
use crate::event::Event;
use crate::expand::Occurrence;
use crate::store::{write_atomic, Store};
use crate::views::{day_view, month_view, week_view, ViewConfig};
use editor::{reminder_text, repeat_text, Editor, Focus};
use rosie_app::rosie_platform::Key;
use rosie_app::rosie_ui::gesture::Dir;
use rosie_app::rosie_ui::icons::Icon;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, AppEnv, Ctx, Flow, RosieApp};
use std::path::{Path, PathBuf};
use std::time::Duration;
use widgets::{MonthTile, WeekRow};

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAY_ITEMS_PER_PAGE: usize = 6;
const POLL_SECS: u64 = 30;

/// Where the events live: `ROSIE_CALENDAR_DIR`, else under `ROSIE_SIM_ROOT` in the
/// sim, else the device path.
pub fn events_dir(env: &AppEnv) -> PathBuf {
    if let Some(d) = std::env::var_os("ROSIE_CALENDAR_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(d);
    }
    match &env.sim_root {
        Some(r) => r.join("eros/calendar"),
        None => PathBuf::from(crate::store::DEVICE_DEFAULT_DIR),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Month,
    Week,
    Day,
}

enum Screen {
    Browse,
    Edit(Box<Editor>),
    Confirm(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    Close,
    Back,
    SetMode(Mode),
    Prev,
    Next,
    Today,
    PickDay(Date),
    PagePrev,
    PageNext,
    NewEvent,
    OpenEvent(String),
    Focus(Focus, usize),
    Key(KeyPress),
    DayStep(i64),
    MonthStep(i64),
    StartStep(i32),
    LengthStep(i32),
    ToggleAllDay,
    CycleRepeat,
    CycleReminder,
    Save,
    AskDelete,
    ConfirmDelete,
    CancelEdit,
    Dismiss(usize),
    Poll,
}

pub struct CalApp {
    store: Store,
    cfg: ViewConfig,
    mode: Mode,
    cursor: Date,
    today: Date,
    day_page: usize,
    screen: Screen,
    banner: Vec<DueAlarm>,
    reminders: ReminderState,
    state_path: PathBuf,
    synced: bool,
    notice: Option<String>,
}

fn unix_now(env: &AppEnv) -> i64 {
    if env.platform == "sim" {
        return rosie_app::rosie_platform::sim::SIM_UNIX;
    }
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn load_state(path: &Path, now: i64) -> ReminderState {
    std::fs::read_to_string(path).ok().and_then(|s| ReminderState::from_text(&s)).unwrap_or_else(|| ReminderState::starting_at(now))
}

impl CalApp {
    pub fn new(store: Store, env: &AppEnv) -> CalApp {
        let now = unix_now(env);
        let today = Ndt(now).date();
        let state_path = env.data.join("last-check");
        CalApp {
            store,
            cfg: ViewConfig::default(),
            mode: Mode::Month,
            cursor: today,
            today,
            day_page: 0,
            screen: Screen::Browse,
            banner: vec![],
            reminders: load_state(&state_path, now),
            state_path,
            synced: false,
            notice: None,
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }
    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn cursor(&self) -> Date {
        self.cursor
    }
    pub fn banner(&self) -> &[DueAlarm] {
        &self.banner
    }
    pub fn is_editing(&self) -> bool {
        matches!(self.screen, Screen::Edit(_))
    }

    /// Read the clock, rescan the store and collect due reminders. Returns whether
    /// anything visible changed.
    fn sync(&mut self, cx: &mut Ctx) -> bool {
        let clock = &cx.platform_mut().clock;
        let (unix, off) = (clock.unix(), clock.utc_offset());
        let today = Ndt(unix).shift(off).date();
        let mut changed = off != self.cfg.utc_offset_secs;
        self.cfg.utc_offset_secs = off;
        if today != self.today {
            if self.cursor == self.today {
                self.cursor = today;
            }
            self.today = today;
            changed = true;
        }
        if !matches!(self.screen, Screen::Edit(_)) {
            let _ = self.store.refresh();
        }
        let due = self.reminders.poll(&self.store.events(), unix, off);
        let _ = write_atomic(&self.state_path, self.reminders.to_text().as_bytes());
        if !due.is_empty() {
            self.banner.extend(due);
            changed = true;
        }
        self.synced = true;
        changed
    }

    fn period_title(&self) -> String {
        let c = self.cursor;
        match self.mode {
            Mode::Month => format!("{} {}", MONTHS[c.month as usize - 1], c.year),
            Mode::Week => {
                let s = crate::views::week_start_of(c, &self.cfg);
                let e = s.add_days(6);
                if s.month == e.month {
                    format!("{} - {} {} {}", s.day, e.day, &MONTHS[e.month as usize - 1][..3], e.year)
                } else {
                    format!("{} {} - {} {} {}", s.day, &MONTHS[s.month as usize - 1][..3], e.day, &MONTHS[e.month as usize - 1][..3], e.year)
                }
            }
            Mode::Day => format!("{} {} {} {}", c.weekday().short_name(), c.day, &MONTHS[c.month as usize - 1][..3], c.year),
        }
    }

    fn shift(&mut self, dir: i64) {
        self.cursor = match self.mode {
            Mode::Month => self.cursor.add_months(dir),
            Mode::Week => self.cursor.add_days(7 * dir),
            Mode::Day => self.cursor.add_days(dir),
        };
        self.day_page = 0;
    }

    fn open_new(&mut self) {
        let hour = if self.cursor == self.today { 9.max(self.reminders_hour() + 1).min(22) } else { 9 };
        self.screen = Screen::Edit(Box::new(Editor::new_event(self.cursor, hour, &self.cfg)));
    }

    fn reminders_hour(&self) -> i32 {
        ((self.reminders.last_check_unix + self.cfg.utc_offset_secs as i64).rem_euclid(86400) / 3600) as i32
    }

    // ------------------------------------------------------------ views

    fn browse_view(&mut self, cx: &Ctx) -> El<Msg> {
        let mut col = column(vec![]).gap(S).padding(Insets::new(S, MARGIN, M, MARGIN));
        for (i, a) in self.banner.iter().take(2).enumerate() {
            let (h, m, _) = a.occurrence_start.hms();
            let when = if a.all_day { "all day".to_string() } else { format!("{h:02}:{m:02}") };
            let mut text = format!("{} ({})", a.description, when);
            if text.chars().count() > 44 {
                text = text.chars().take(43).collect::<String>() + "\u{2026}";
            }
            col = col.push(primary(format!("Reminder: {text}"), Msg::Dismiss(i)).el());
        }
        if self.banner.len() > 2 {
            col = col.push(label(format!("{} more reminders", self.banner.len() - 2), CAPTION).center().el());
        }
        let idx = match self.mode {
            Mode::Month => 0,
            Mode::Week => 1,
            Mode::Day => 2,
        };
        col = col.push(
            segmented(vec!["Month".into(), "Week".into(), "Day".into()], idx, |i| {
                Msg::SetMode([Mode::Month, Mode::Week, Mode::Day][i])
            })
            .el(),
        );
        let nav = row(vec![])
            .gap(S)
            .cross(Cross::Center)
            .item(Size::Auto, icon_button(Icon::Back, Msg::Prev).el())
            .flex(1, label(self.period_title(), TITLE).lines(1).center().el())
            .item(Size::Auto, quiet("Today", Msg::Today).el())
            .item(Size::Auto, icon_button(Icon::Forward, Msg::Next).el());
        col = col.push(nav.el());
        let events = self.store.events();
        let content: El<Msg> = match self.mode {
            Mode::Month => self.month_el(&events),
            Mode::Week => self.week_el(&events),
            Mode::Day => self.day_el(&events),
        };
        col = col.flex(1, content);
        if let Some(n) = &self.notice {
            col = col.push(label(n.clone(), CAPTION).center().el());
        }
        app_frame(cx, "Calendar", Msg::Close, col.el())
    }

    fn month_el(&self, events: &[Event]) -> El<Msg> {
        let mv = month_view(events, self.cursor.year, self.cursor.month, self.today, &self.cfg);
        let mut hdr = row(vec![]).gap(4);
        for w in mv.headers {
            hdr = hdr.flex(1, label(w.short_name(), CAPTION).center().el());
        }
        let mut col = column(vec![]).gap(4).fixed(26, hdr.el());
        for week in mv.weeks.iter() {
            let mut r = row(vec![]).gap(4).cross(Cross::Stretch);
            for cell in week {
                r = r.flex(
                    1,
                    MonthTile {
                        day: cell.date.day,
                        in_month: cell.in_month,
                        today: cell.is_today,
                        selected: cell.date == self.cursor,
                        events: cell.events.len(),
                        on_tap: Msg::PickDay(cell.date),
                        r: Default::default(),
                    }
                    .el(),
                );
            }
            col = col.flex(1, r.el());
        }
        col.el()
    }

    fn week_el(&self, events: &[Event]) -> El<Msg> {
        let wv = week_view(events, self.cursor, self.today, &self.cfg);
        let mut col = column(vec![]);
        for cell in wv.days.iter() {
            let n = cell.events.len();
            let mut lines: Vec<String> = cell.events.iter().take(if n > 3 { 2 } else { 3 }).map(|o| occ_line(o, cell.date)).collect();
            if n > 3 {
                lines.push(format!("+{} more", n - 2));
            }
            col = col.flex(
                1,
                WeekRow {
                    weekday: cell.date.weekday().short_name(),
                    day: cell.date.day,
                    today: cell.is_today,
                    selected: cell.date == self.cursor,
                    lines,
                    on_tap: Msg::PickDay(cell.date),
                    r: Default::default(),
                }
                .el(),
            );
        }
        col.el()
    }

    fn day_el(&mut self, events: &[Event]) -> El<Msg> {
        let dv = day_view(events, self.cursor, self.today, &self.cfg);
        let mut items: Vec<(String, String, String)> = Vec::new();
        for o in &dv.all_day {
            items.push((o.uid.clone(), title_of(o), sub_line(o, "All day".into())));
        }
        for t in &dv.timed {
            let a = hm(t.from_secs);
            let when = if t.to_secs > t.from_secs { format!("{a} - {}", hm(t.to_secs)) } else { a };
            items.push((t.occ.uid.clone(), title_of(&t.occ), sub_line(&t.occ, when)));
        }
        let (range, pages) = page_range(items.len(), DAY_ITEMS_PER_PAGE, self.day_page);
        self.day_page = self.day_page.min(pages - 1);
        let mut list = column(vec![]);
        if items.is_empty() {
            list = list.flex(1, center(label("Nothing planned.", BODY.color(INK_2)).el()).el());
        } else {
            let slice = &items[range];
            for (k, (uid, title, sub)) in slice.iter().enumerate() {
                let mut r = list_row(title.clone()).subtitle(sub.clone()).trailing(Trailing::Chevron).on_tap(Msg::OpenEvent(uid.clone()));
                if k + 1 == slice.len() {
                    r = r.no_divider();
                }
                list = list.push(r.el());
            }
            list = list.spacer();
        }
        let mut col = column(vec![]).gap(S).flex(1, list.el());
        if pages > 1 {
            col = col.push(pager(self.day_page, pages, Msg::PagePrev, Msg::PageNext).el());
        }
        col = col.push(primary("Add event", Msg::NewEvent).icon(Icon::Plus).el());
        col.el()
    }

    fn edit_view(&self, cx: &Ctx, ed: &Editor) -> El<Msg> {
        let field = |f: Focus, value: &str, ph: &str| {
            let on = ed.focus == f;
            let mut t = text_field(value, ph).focused(on).on_tap_at(move |i| Msg::Focus(f, i));
            if on {
                t = t.cursor(ed.cursor);
            }
            t
        };
        let title_f = field(Focus::Title, &ed.title, "Title");
        let loc_f = field(Focus::Location, &ed.location, "Location");
        let desc_f = field(Focus::Description, &ed.description, "Description");
        let head = if ed.base.is_some() { "Edit event" } else { "New event" };
        if ed.focus != Focus::None {
            let label_txt = if ed.focus == Focus::Description { "Done" } else { "Next" };
            let col = column(vec![])
                .gap(S)
                .padding(Insets::new(S, MARGIN, 0, MARGIN))
                .fixed(FIELD_H, title_f.el())
                .fixed(FIELD_H, loc_f.el())
                .fixed(FIELD_H, desc_f.el())
                .spacer()
                .push(keyboard(ed.kb, Msg::Key).cursor_keys(true).enter_label(label_txt).el());
            return app_frame(cx, head, Msg::CancelEdit, col.el());
        }
        let step = |name: &str, value: String, btns: Vec<(&str, Msg)>| -> El<Msg> {
            let mut r = row(vec![]).gap(S).cross(Cross::Center).fixed(110, label(name, BODY).el()).flex(1, label(value, BODY).lines(1).el());
            for (t, m) in btns {
                r = r.item(Size::Auto, secondary(t, m).el());
            }
            r.el()
        };
        let mut rows = column(vec![])
            .gap(10)
            .padding(Insets::new(S, MARGIN, M, MARGIN))
            .fixed(FIELD_H, title_f.el())
            .fixed(FIELD_H, loc_f.el())
            .fixed(FIELD_H, desc_f.el());
        rows = rows.fixed(
            BUTTON_H,
            row(vec![])
                .gap(S)
                .cross(Cross::Center)
                .fixed(110, label("All day", BODY).el())
                .spacer()
                .item(Size::Auto, toggle(ed.all_day, Msg::ToggleAllDay).el())
                .el(),
        );
        let d = ed.date;
        rows = rows.fixed(
            BUTTON_H,
            step("Date", format!("{} {} {}", d.weekday().short_name(), d.day, &MONTHS[d.month as usize - 1][..3]), vec![("-1d", Msg::DayStep(-1)), ("+1d", Msg::DayStep(1))]),
        );
        rows = rows.fixed(
            BUTTON_H,
            step("Month", format!("{} {}", &MONTHS[d.month as usize - 1][..3], d.year), vec![("-1m", Msg::MonthStep(-1)), ("+1m", Msg::MonthStep(1))]),
        );
        if !ed.all_day {
            rows = rows.fixed(
                BUTTON_H,
                step(
                    "Start",
                    ed.start_text(),
                    vec![("-1h", Msg::StartStep(-60)), ("+1h", Msg::StartStep(60)), ("-15m", Msg::StartStep(-15)), ("+15m", Msg::StartStep(15))],
                ),
            );
            rows = rows.fixed(
                BUTTON_H,
                step("Length", ed.length_text(), vec![("-30m", Msg::LengthStep(-30)), ("+30m", Msg::LengthStep(30))]),
            );
        } else {
            rows = rows.fixed(BUTTON_H, step("Length", ed.length_text(), vec![("-1d", Msg::LengthStep(-1)), ("+1d", Msg::LengthStep(1))]));
        }
        let pick = |name: &str, value: String, m: Msg| -> El<Msg> {
            row(vec![]).gap(S).cross(Cross::Center).fixed(110, label(name, BODY).el()).flex(1, secondary(value, m).el()).el()
        };
        rows = rows.fixed(BUTTON_H, pick("Repeat", repeat_text(ed.repeat).into(), Msg::CycleRepeat));
        rows = rows.fixed(BUTTON_H, pick("Remind", reminder_text(ed.reminder()), Msg::CycleReminder));
        rows = rows.spacer();
        let mut btns = row(vec![]).gap(M).flex(1, primary("Save", Msg::Save).el());
        if ed.base.is_some() {
            btns = btns.flex(1, secondary("Delete", Msg::AskDelete).el());
        }
        btns = btns.flex(1, quiet("Cancel", Msg::CancelEdit).el());
        rows = rows.push(btns.el());
        app_frame(cx, head, Msg::CancelEdit, rows.el())
    }

    fn confirm_view(&self, cx: &Ctx, uid: &str) -> El<Msg> {
        let ev = self.store.get(uid);
        let name = ev.as_ref().map(|e| e.summary.clone()).unwrap_or_default();
        let repeats = ev.as_ref().is_some_and(|e| e.rrule.is_some());
        let mut col = column(vec![])
            .gap(XL)
            .padding(Insets::xy(MARGIN, XXL))
            .push(label("Delete this event?", TITLE).center().el())
            .push(label(if name.is_empty() { "(untitled)".to_string() } else { name }, BODY).lines(2).center().el());
        if repeats {
            col = col.push(label("It repeats: every occurrence is deleted.", CAPTION).center().el());
        }
        col = col.push(primary("Delete", Msg::ConfirmDelete).el()).push(secondary("Keep", Msg::CancelEdit).el()).spacer();
        app_frame(cx, "Delete event", Msg::CancelEdit, col.el())
    }
}

fn hm(secs: i64) -> String {
    format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
}

fn title_of(o: &Occurrence) -> String {
    if o.summary.is_empty() {
        "(untitled)".into()
    } else {
        o.summary.clone()
    }
}

fn sub_line(o: &Occurrence, when: String) -> String {
    let mut s = when;
    if !o.location.is_empty() {
        s.push_str(" \u{b7} ");
        s.push_str(&o.location);
    }
    if o.recurring {
        s.push_str(" \u{b7} repeats");
    }
    s
}

fn occ_line(o: &Occurrence, day: Date) -> String {
    let t = if o.all_day {
        "All day".to_string()
    } else if o.start.date() == day {
        let (h, m, _) = o.start.hms();
        format!("{h:02}:{m:02}")
    } else {
        "cont.".to_string()
    };
    format!("{t}  {}", title_of(o))
}

impl RosieApp for CalApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        match std::mem::replace(&mut self.screen, Screen::Browse) {
            Screen::Browse => self.browse_view(cx),
            Screen::Edit(ed) => {
                let el = self.edit_view(cx, &ed);
                self.screen = Screen::Edit(ed);
                el
            }
            Screen::Confirm(uid) => {
                let el = self.confirm_view(cx, &uid);
                self.screen = Screen::Confirm(uid);
                el
            }
        }
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        if !self.synced && msg != Msg::Poll {
            self.sync(cx);
        }
        self.notice = None;
        let content = Flow::Redraw(Change::Content);
        let screen = Flow::Redraw(Change::Screen);
        match msg {
            Msg::Close => return Flow::Exit(0),
            Msg::Back => {
                return match self.screen {
                    Screen::Browse => Flow::Exit(0),
                    _ => self.update(Msg::CancelEdit, cx),
                }
            }
            Msg::SetMode(m) => {
                self.mode = m;
                self.day_page = 0;
                return screen;
            }
            Msg::Prev => {
                self.shift(-1);
                return content;
            }
            Msg::Next => {
                self.shift(1);
                return content;
            }
            Msg::Today => {
                self.cursor = self.today;
                self.day_page = 0;
                return content;
            }
            Msg::PickDay(d) => {
                self.cursor = d;
                self.mode = Mode::Day;
                self.day_page = 0;
                return screen;
            }
            Msg::PagePrev => {
                self.day_page = self.day_page.saturating_sub(1);
                return content;
            }
            Msg::PageNext => {
                self.day_page += 1;
                return content;
            }
            Msg::NewEvent => {
                self.open_new();
                return screen;
            }
            Msg::OpenEvent(uid) => {
                if let Some(ev) = self.store.get(&uid) {
                    self.screen = Screen::Edit(Box::new(Editor::from_event(&ev, &self.cfg)));
                    return screen;
                }
                return Flow::Stay;
            }
            Msg::Dismiss(i) => {
                if i < self.banner.len() {
                    self.banner.remove(i);
                }
                return content;
            }
            Msg::Poll => {
                return if self.sync(cx) { content } else { Flow::Stay };
            }
            Msg::CancelEdit => {
                self.screen = Screen::Browse;
                return screen;
            }
            Msg::ConfirmDelete => {
                if let Screen::Confirm(uid) = &self.screen {
                    if let Err(e) = self.store.delete(uid) {
                        self.notice = Some(format!("Could not delete: {e}"));
                    }
                }
                self.screen = Screen::Browse;
                return screen;
            }
            _ => {}
        }
        // Editor messages.
        let Screen::Edit(ed) = &mut self.screen else { return Flow::Stay };
        match msg {
            Msg::Focus(f, i) => ed.focus_at(f, Some(i)),
            Msg::Key(k) => {
                let mut kb = ed.kb;
                let mut cur = ed.cursor;
                let out = match ed.focused_text() {
                    Some(t) => kb.apply_at(k, t, &mut cur),
                    None => None,
                };
                ed.kb = kb;
                ed.cursor = cur;
                match out {
                    Some(KeyPress::Enter) => match ed.focus {
                        Focus::Title => ed.focus_at(Focus::Location, None),
                        Focus::Location => ed.focus_at(Focus::Description, None),
                        _ => ed.focus = Focus::None,
                    },
                    Some(KeyPress::Hide) => ed.focus = Focus::None,
                    _ => {}
                }
            }
            Msg::DayStep(d) => ed.step_days(d),
            Msg::MonthStep(d) => ed.step_months(d),
            Msg::StartStep(m) => ed.step_start(m),
            Msg::LengthStep(m) => ed.step_length(m),
            Msg::ToggleAllDay => ed.toggle_all_day(),
            Msg::CycleRepeat => ed.cycle_repeat(),
            Msg::CycleReminder => ed.cycle_reminder(),
            Msg::AskDelete => {
                if let Some(b) = &ed.base {
                    let uid = b.uid.clone();
                    self.screen = Screen::Confirm(uid);
                    return screen;
                }
            }
            Msg::Save => {
                let ev = ed.to_event();
                let date = ed.date;
                let res = if ed.base.is_some() { self.store.update(&ev) } else { self.store.create(ev).map(|_| ()) };
                match res {
                    Ok(()) => {
                        self.cursor = date;
                        self.screen = Screen::Browse;
                        return screen;
                    }
                    Err(e) => self.notice = Some(format!("Could not save: {e}")),
                }
            }
            _ => return Flow::Stay,
        }
        content
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        let browse = matches!(self.screen, Screen::Browse);
        match key {
            Key::PageForward if browse => Some(Msg::Next),
            Key::PageBack if browse => Some(Msg::Prev),
            Key::Back => Some(Msg::Back),
            _ => None,
        }
    }

    fn swipe(&mut self, dir: Dir, _cx: &mut Ctx) -> Option<Msg> {
        if !matches!(self.screen, Screen::Browse) {
            return None;
        }
        match dir {
            Dir::Left => Some(Msg::Next),
            Dir::Right => Some(Msg::Prev),
            _ => None,
        }
    }

    fn tick(&mut self, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Poll)
    }

    fn tick_every(&self) -> Option<Duration> {
        // Poll quickly until the first clock read, then every 30 s.
        Some(Duration::from_secs(if self.synced { POLL_SECS } else { 1 }))
    }
}

/// Weekday of the first grid column, for documentation and tests.
pub fn first_weekday(cfg: &ViewConfig) -> Weekday {
    cfg.week_start
}
