//! The Rosie UI layer: month, week, day and agenda views, the event editor, the
//! accounts screens and the reminder banner. All logic lives in the core modules and in
//! `caldav`; the UI maps state to widgets and messages to state changes.
//!
//! - `browse`: the main screen (views, footer status line)
//! - `editor`, `editor_view`: the event editor, delete confirmation, read-only detail
//! - `accounts`, `add_account`: CalDAV accounts, calendars, add/remove
//! - `remote`: calendar numbering, merged event list, status line
//! - `agenda`, `marks`, `widgets`, `settings`, `probe`, `tzshim`: helpers

pub mod accounts;
pub mod add_account;
pub mod agenda;
mod browse;
pub mod editor;
mod editor_view;
pub mod marks;
pub mod probe;
pub mod remote;
pub mod settings;
mod tzshim;
mod widgets;

use crate::alarms::{DueAlarm, ReminderState};
use crate::caldav::{default_transport_factory, CalDav, Options, ServiceEvent};
use crate::civil::{Date, Ndt, Weekday};
use crate::event::Event;
use crate::expand::Occurrence;
use crate::store::{write_atomic, Store};
use crate::tz::Tz;
use crate::views::ViewConfig;
use add_account::{AddForm, Field, FormStatus};
use editor::{Editor, Focus};
use probe::Probe;
use remote::Remote;
use rosie_app::rosie_platform::Key;
use rosie_app::rosie_ui::gesture::Dir;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{AppEnv, Ctx, Flow, RosieApp, TypedKey};
use settings::Settings;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAY_ITEMS_PER_PAGE: usize = 6;
const POLL_SECS: u64 = 30;
/// Longest the UI waits for the cache warm-up when a screen needs the calendar list.
const WARM_WAIT: Duration = Duration::from_secs(10);
/// Test hook bound for `settle` (real time).
const SETTLE_LIMIT: Duration = Duration::from_secs(60);
const NOTICE_SECS: i64 = 15;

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

/// The sim's fixed clock, for `Options::now` (so service and UI agree in the sim).
pub fn sim_now() -> i64 {
    rosie_app::rosie_platform::sim::SIM_UNIX
}

/// Service options for the app: the persisted sync window, the sim clock in the sim.
pub fn caldav_options(env: &AppEnv) -> Options {
    let s = Settings::load(&env.data);
    let mut o = Options {
        months_back: s.months_back,
        months_forward: s.months_forward,
        ..Options::default()
    };
    if env.platform == "sim" {
        o.now = sim_now;
    }
    o
}

/// Open the service on `$ROSIE_APP_DATA/caldav`; conflict copies go to the events folder.
pub fn open_caldav(env: &AppEnv, events: &Path) -> Option<CalDav> {
    CalDav::open_with(
        &env.data.join("caldav"),
        events,
        default_transport_factory(),
        caldav_options(env),
    )
    .ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Month,
    Week,
    Day,
    Agenda,
}

pub(crate) enum Screen {
    Browse,
    Edit(Box<Editor>),
    /// Delete confirmation for (calendar, uid).
    Confirm(u32, String),
    /// Read-only event of a read-only calendar.
    Detail(Box<Event>),
    Accounts,
    AddAccount(Box<AddForm>),
    /// Remove-account confirmation (account id).
    RemoveAccount(String),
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
    OpenEvent(u32, String),
    Focus(Focus, usize),
    Key(KeyPress),
    DayStep(i64),
    MonthStep(i64),
    StartStep(i32),
    LengthStep(i32),
    ToggleAllDay,
    CycleRepeat,
    CycleReminder,
    CycleCalendar,
    Save,
    AskDelete,
    ConfirmDelete,
    CancelEdit,
    Dismiss(usize),
    Poll,
    // accounts
    OpenAccounts,
    ToggleCal(String),
    SyncNow(String),
    AskRemove(String),
    ConfirmRemove,
    WindowBack(i32),
    WindowForward(i32),
    AddAccount,
    FormFocus(Field, usize),
    FormToggleHttp,
    FormTest,
    FormAdd,
    /// Redraw the screen as it is (a keyboard was plugged in or out).
    Redraw,
}

pub struct CalApp {
    store: Store,
    cfg: ViewConfig,
    tz: Tz,
    /// Where Rosie's timezone file is looked up from (the app data dir).
    data_dir: PathBuf,
    mode: Mode,
    cursor: Date,
    today: Date,
    day_page: usize,
    acc_page: usize,
    screen: Screen,
    banner: Vec<DueAlarm>,
    reminders: ReminderState,
    state_path: PathBuf,
    synced: bool,
    notice: Option<String>,
    notice_at: i64,
    /// Local events (`..local_n`, cal 0) then the visible remote events (cal 1..).
    merged: Vec<Event>,
    local_n: usize,
    remote: Remote,
    settings: Settings,
    local_checked: i64,
    /// Last clock reading (unix), for messages.
    now: i64,
    last_cal: u32,
    probe: Option<Probe>,
}

fn unix_now(env: &AppEnv) -> i64 {
    if env.platform == "sim" {
        return sim_now();
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn load_state(path: &Path, now: i64) -> ReminderState {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| ReminderState::from_text(&s))
        .unwrap_or_else(|| ReminderState::starting_at(now))
}

impl CalApp {
    /// The app with its CalDAV service opened on `$ROSIE_APP_DATA/caldav`.
    pub fn new(store: Store, env: &AppEnv) -> CalApp {
        let caldav = open_caldav(env, store.dir());
        CalApp::build(store, caldav, env)
    }

    /// The app with a given service (tests inject a transport factory this way).
    pub fn with_caldav(store: Store, caldav: CalDav, env: &AppEnv) -> CalApp {
        CalApp::build(store, Some(caldav), env)
    }

    fn build(store: Store, caldav: Option<CalDav>, env: &AppEnv) -> CalApp {
        let now = unix_now(env);
        let today = Ndt(now).date();
        let state_path = env.data.join("last-check");
        let tz = Tz::from_data_dir(&env.data, 0);
        store.register_timezones(&tz);
        let settings = Settings::load(&env.data);
        if let Some(s) = &caldav {
            s.set_window(settings.months_back, settings.months_forward);
            tzshim::set_tz(s, &tz);
        }
        let merged = store.events();
        let local_n = merged.len();
        CalApp {
            store,
            cfg: ViewConfig::default(),
            tz,
            data_dir: env.data.clone(),
            mode: Mode::Month,
            cursor: today,
            today,
            day_page: 0,
            acc_page: 0,
            screen: Screen::Browse,
            banner: vec![],
            reminders: load_state(&state_path, now),
            state_path,
            synced: false,
            notice: None,
            notice_at: 0,
            merged,
            local_n,
            remote: Remote::new(caldav),
            settings,
            local_checked: 0,
            now,
            last_cal: 0,
            probe: None,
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
    /// All events shown (local first, then visible remote ones).
    pub fn events(&self) -> &[Event] {
        &self.merged
    }
    /// The test hook (see `probe`); keep a clone of it before handing the app to `run_with`.
    pub fn probe(&mut self) -> Probe {
        self.probe.get_or_insert_with(Default::default).clone()
    }

    fn notify(&mut self, text: String, now: i64) {
        self.notice = Some(text);
        self.notice_at = now;
    }

    fn clock(cx: &mut Ctx) -> (i64, i32) {
        let c = &cx.platform_mut().clock;
        (c.unix(), c.utc_offset())
    }

    fn multi(&self) -> bool {
        self.remote.multi()
    }

    /// The master event of (calendar, uid).
    fn find_event(&self, cal: u32, uid: &str) -> Option<Event> {
        if cal == 0 {
            return self.store.get(uid);
        }
        self.merged[self.local_n..]
            .iter()
            .find(|e| e.cal == cal && e.uid == uid && e.recurrence_id.is_none())
            .cloned()
    }

    /// Re-read the local events into the merged list. Returns whether they changed.
    fn reload_local(&mut self) -> bool {
        let fresh = self.store.events();
        if self.merged[..self.local_n] == fresh[..] {
            return false;
        }
        let n = fresh.len();
        self.merged.splice(..self.local_n, fresh);
        self.local_n = n;
        true
    }

    /// Re-read the calendar list and the remote events (cheap when nothing moved).
    fn reload_remote(&mut self) -> bool {
        self.remote
            .refresh(&mut self.merged, self.local_n, BTreeMap::new(), &self.tz)
    }

    /// Read the clock, rescan the store and collect due reminders. Returns whether
    /// anything visible changed.
    fn sync(&mut self, cx: &mut Ctx) -> bool {
        let (unix, off) = Self::clock(cx);
        // The zone Rosie wrote next to the app data wins; else the clock's offset.
        let zone = crate::tz::read_zone_name(&self.data_dir);
        let mut changed = self.tz.set_device(zone.as_deref(), off);
        if changed {
            if let Some(s) = &self.remote.svc {
                tzshim::set_tz(s, &self.tz);
            }
        }
        let today = self.tz.utc_to_local(Ndt(unix)).date();
        if today != self.today {
            if self.cursor == self.today {
                self.cursor = today;
            }
            self.today = today;
            changed = true;
        }
        if !matches!(self.screen, Screen::Edit(_)) {
            let _ = self.store.refresh();
            self.store.register_timezones(&self.tz);
            changed |= self.reload_local();
        }
        let due = self.reminders.poll(&self.merged, unix, &self.tz);
        let _ = write_atomic(&self.state_path, self.reminders.to_text().as_bytes());
        if !due.is_empty() {
            self.banner.extend(due);
            changed = true;
        }
        self.synced = true;
        self.local_checked = unix;
        self.now = unix;
        changed
    }

    /// One tick: local rescan every 30 s, service events, auto-sync, notice expiry.
    fn poll(&mut self, cx: &mut Ctx) -> bool {
        let (unix, _) = Self::clock(cx);
        self.now = unix;
        let mut changed = false;
        if !self.synced || unix - self.local_checked >= POLL_SECS as i64 {
            changed |= self.sync(cx);
        }
        changed |= self.poll_service(unix, cx);
        if self.notice.is_some() && unix - self.notice_at > NOTICE_SECS {
            self.notice = None;
            changed = true;
        }
        changed
    }

    fn syncing(&self) -> bool {
        self.remote.svc.as_ref().is_some_and(|s| s.is_syncing())
    }

    fn poll_service(&mut self, unix: i64, cx: &mut Ctx) -> bool {
        let Some(svc) = self.remote.svc.clone() else {
            return false;
        };
        let mut changed = false;
        if let Some(warm) = self.remote.take_warm() {
            self.apply_warm(&svc, warm);
            changed = true;
        }
        for ev in svc.poll() {
            changed = true;
            match ev {
                ServiceEvent::Progress(s) => {
                    if let Screen::AddAccount(f) = &mut self.screen {
                        if matches!(f.status, FormStatus::Working(_)) {
                            f.status = FormStatus::Working(s);
                            continue;
                        }
                    }
                    self.remote.progress = Some(s);
                }
                ServiceEvent::SyncDone(rep) => {
                    self.remote.progress = None;
                    self.remote.last_error = rep.error.clone();
                    if rep.conflicts > 0 {
                        let n = rep.conflicts;
                        let text = format!(
                            "{n} conflict{}: your version was kept as 'Conflict copy: \u{2026}' in Local",
                            if n == 1 { "" } else { "s" }
                        );
                        self.notify(text, unix);
                        let _ = self.store.refresh();
                        self.reload_local();
                    }
                    self.reload_remote();
                }
                ServiceEvent::Changed => {
                    self.reload_remote();
                }
                ServiceEvent::TestOk(names) => {
                    if let Screen::AddAccount(f) = &mut self.screen {
                        let n = names.len();
                        f.status = FormStatus::Ok(format!(
                            "Connected: {n} calendar{}",
                            if n == 1 { "" } else { "s" }
                        ));
                    }
                }
                ServiceEvent::AccountError(e) => {
                    if let Screen::AddAccount(f) = &mut self.screen {
                        f.status = FormStatus::Failed(e.message_at(unix));
                    }
                }
                ServiceEvent::AccountAdded(id) => {
                    if matches!(self.screen, Screen::AddAccount(_)) {
                        self.screen = Screen::Accounts; // drops (and wipes) the form
                        self.acc_page = 0;
                    }
                    self.reload_remote();
                    self.remote.progress = Some("Syncing\u{2026}".into());
                    svc.start_sync(Some(&id));
                }
            }
        }
        if self.remote.warmed
            && !svc.is_syncing()
            && svc.should_auto_sync(unix)
            && svc.start_sync(None)
        {
            self.remote.progress = Some("Syncing\u{2026}".into());
            changed = true;
        }
        if cx.env().platform == "sim" && self.busy() {
            // The sim's clock is virtual: give worker threads a moment of real time.
            std::thread::sleep(Duration::from_millis(5));
        }
        changed
    }

    fn apply_warm(&mut self, svc: &CalDav, warm: remote::Warm) {
        let infos: Vec<_> = warm.iter().map(|(i, _)| i.clone()).collect();
        let mut pre: BTreeMap<String, _> = warm
            .into_iter()
            .filter_map(|(i, s)| s.map(|s| (i.id, s)))
            .collect();
        self.remote.accounts = svc.accounts();
        self.remote
            .set_infos(infos, &mut self.merged, self.local_n, &mut pre, &self.tz);
    }

    /// Finish the cache warm-up now if it is still running (bounded wait), so a screen
    /// that needs the calendar list never sees it half loaded.
    fn ensure_warm(&mut self) {
        let Some(svc) = self.remote.svc.clone() else {
            return;
        };
        if let Some(warm) = self.remote.wait_warm(WARM_WAIT) {
            self.apply_warm(&svc, warm);
        }
    }

    /// Test hook (probe only): poll until no worker runs, so every queued message and
    /// every assertion sees the finished result of the previous step whatever the speed
    /// of the machine. Bounded by `SETTLE_LIMIT` of real time; overrunning it is recorded
    /// in the probe and fails the test.
    fn settle(&mut self, cx: &mut Ctx) -> bool {
        let start = std::time::Instant::now();
        let mut changed = self.poll(cx);
        while self.busy() {
            if start.elapsed() > SETTLE_LIMIT {
                if let Some(p) = &self.probe {
                    p.borrow_mut().timed_out = true;
                }
                break;
            }
            if self.remote.warm.is_some() {
                self.ensure_warm();
                changed = true;
            }
            changed |= self.poll_service(self.now, cx);
            std::thread::sleep(Duration::from_millis(2));
        }
        changed
    }

    /// A worker is running (sync, add/test) or the warm-up is not done.
    fn busy(&self) -> bool {
        let form = matches!(&self.screen, Screen::AddAccount(f) if matches!(f.status, FormStatus::Working(_)));
        self.syncing() || form || !self.remote.warmed
    }

    // ------------------------------------------------------------ state changes

    fn period_title(&self) -> String {
        let c = self.cursor;
        match self.mode {
            Mode::Month => format!("{} {}", MONTHS[c.month as usize - 1], c.year),
            Mode::Week => {
                let s = crate::views::week_start_of(c, &self.cfg);
                let e = s.add_days(6);
                if s.month == e.month {
                    format!(
                        "{} - {} {} {}",
                        s.day,
                        e.day,
                        &MONTHS[e.month as usize - 1][..3],
                        e.year
                    )
                } else {
                    format!(
                        "{} {} - {} {} {}",
                        s.day,
                        &MONTHS[s.month as usize - 1][..3],
                        e.day,
                        &MONTHS[e.month as usize - 1][..3],
                        e.year
                    )
                }
            }
            Mode::Day => format!(
                "{} {} {} {}",
                c.weekday().short_name(),
                c.day,
                &MONTHS[c.month as usize - 1][..3],
                c.year
            ),
            Mode::Agenda => format!(
                "From {} {} {}",
                c.day,
                &MONTHS[c.month as usize - 1][..3],
                c.year
            ),
        }
    }

    fn shift(&mut self, dir: i64) {
        self.cursor = match self.mode {
            Mode::Month => self.cursor.add_months(dir),
            Mode::Week | Mode::Agenda => self.cursor.add_days(7 * dir),
            Mode::Day => self.cursor.add_days(dir),
        };
        self.day_page = 0;
    }

    fn open_new(&mut self) {
        self.ensure_warm();
        let hour = if self.cursor == self.today {
            9.max(self.reminders_hour() + 1).min(22)
        } else {
            9
        };
        let mut ed = Editor::new_event(self.cursor, hour, &self.tz);
        let targets = self.remote.targets();
        let cal = if targets.contains(&self.last_cal) {
            self.last_cal
        } else {
            0
        };
        ed.set_calendars(targets, cal);
        self.screen = Screen::Edit(Box::new(ed));
    }

    fn reminders_hour(&self) -> i32 {
        self.tz
            .utc_to_local(Ndt(self.reminders.last_check_unix))
            .hms()
            .0 as i32
    }

    fn open_event(&mut self, cal: u32, uid: &str) -> bool {
        self.ensure_warm();
        let Some(ev) = self.find_event(cal, uid) else {
            return false;
        };
        let writable = cal == 0 || self.remote.info(cal).is_some_and(|i| i.writable);
        if !writable {
            self.screen = Screen::Detail(Box::new(ev));
            return true;
        }
        let mut ed = Editor::from_event(&ev, &self.tz);
        ed.set_calendars(self.remote.targets(), cal);
        self.screen = Screen::Edit(Box::new(ed));
        true
    }

    /// Store the edited event, creating, updating or moving it between calendars.
    fn save_event(&mut self, ed: &Editor) -> Result<(), String> {
        let ev = ed.to_event(&self.tz);
        let (from, to) = (ed.orig_cal, ed.cal);
        let e = |x: crate::Error| x.to_string();
        let svc = self.remote.svc.clone();
        let id_of = |cal: u32, me: &Self| {
            me.remote
                .id_of(cal)
                .ok_or_else(|| "That calendar is not available.".to_string())
        };
        if ed.base.is_none() || from == to {
            match (to, ed.base.is_some()) {
                (0, false) => self
                    .store
                    .create_with_tz(ev, &self.tz)
                    .map(|_| ())
                    .map_err(e)?,
                (0, true) => self.store.update_with_tz(&ev, &self.tz).map_err(e)?,
                (c, is_edit) => {
                    let (id, svc) = (id_of(c, self)?, svc.ok_or("No account.")?);
                    if is_edit {
                        svc.update_event(&id, &ev)
                    } else {
                        svc.create_event(&id, &ev).map(|_| ())
                    }
                    .map_err(e)?;
                }
            }
        } else if from == 0 {
            let (id, svc) = (id_of(to, self)?, svc.ok_or("No account.")?);
            svc.create_event(&id, &ev).map_err(e)?;
            self.store.delete(&ev.uid).map_err(e)?;
        } else if to == 0 {
            let (id, svc) = (id_of(from, self)?, svc.ok_or("No account.")?);
            self.store.create_with_tz(ev.clone(), &self.tz).map_err(e)?;
            svc.delete_event(&id, &ev.uid).map_err(e)?;
        } else {
            let (a, b, svc) = (
                id_of(from, self)?,
                id_of(to, self)?,
                svc.ok_or("No account.")?,
            );
            svc.update_event(&a, &ev).map_err(e)?;
            svc.move_event(&a, &b, &ev.uid).map_err(e)?;
        }
        self.last_cal = to;
        self.reload_local();
        self.reload_remote();
        Ok(())
    }

    fn delete_event(&mut self, cal: u32, uid: &str) -> Result<(), String> {
        if cal == 0 {
            self.store.delete(uid).map_err(|e| e.to_string())?;
        } else {
            let id = self
                .remote
                .id_of(cal)
                .ok_or("That calendar is not available.")?;
            let svc = self.remote.svc.clone().ok_or("No account.")?;
            svc.delete_event(&id, uid).map_err(|e| e.to_string())?;
        }
        self.reload_local();
        self.reload_remote();
        Ok(())
    }

    fn start_sync(&mut self, account: Option<&str>) {
        if let Some(svc) = self.remote.svc.clone() {
            if svc.start_sync(account) {
                self.remote.progress = Some("Syncing\u{2026}".into());
            }
        }
    }
}

/// The system's clock format (Settings, Date & time), as of the last `view`: 24-hour, or
/// 12-hour with AM/PM. Every time of day the app writes goes through [`clock`].
static H24: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// A time of day (minutes after midnight) in the system's format: "09:05" / "14:30", or
/// "9:05 AM" / "2:30 PM".
pub(crate) fn clock(minutes: i64) -> String {
    clock_as(minutes, H24.load(std::sync::atomic::Ordering::Relaxed))
}

fn clock_as(minutes: i64, h24: bool) -> String {
    let m = minutes.rem_euclid(24 * 60);
    let (h, mi) = ((m / 60) as u8, (m % 60) as u8);
    if h24 {
        format!("{h:02}:{mi:02}")
    } else {
        rosie_app::rosie_platform::fmt_clock(h, mi, false)
    }
}

#[cfg(test)]
mod clock_tests {
    use super::clock_as;

    #[test]
    fn times_follow_the_system_clock_format() {
        assert_eq!(clock_as(9 * 60 + 5, true), "09:05");
        assert_eq!(clock_as(14 * 60 + 30, true), "14:30");
        assert_eq!(clock_as(9 * 60 + 5, false), "9:05 AM");
        assert_eq!(clock_as(14 * 60 + 30, false), "2:30 PM");
        assert_eq!(clock_as(0, false), "12:00 AM");
        assert_eq!(clock_as(12 * 60, false), "12:00 PM");
        // An end time past midnight wraps.
        assert_eq!(clock_as(25 * 60, false), "1:00 AM");
    }
}

pub(crate) fn hm(secs: i64) -> String {
    clock(secs / 60)
}

pub(crate) fn title_of(o: &Occurrence) -> String {
    if o.summary.is_empty() {
        "(untitled)".into()
    } else {
        o.summary.clone()
    }
}

pub(crate) fn sub_line(o: &Occurrence, when: String) -> String {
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

pub(crate) fn occ_line(o: &Occurrence, day: Date) -> String {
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
        H24.store(cx.hour24(), std::sync::atomic::Ordering::Relaxed);
        match std::mem::replace(&mut self.screen, Screen::Browse) {
            Screen::Browse => self.browse_view(cx),
            Screen::Edit(ed) => {
                let el = self.edit_view(cx, &ed);
                self.screen = Screen::Edit(ed);
                el
            }
            Screen::Confirm(cal, uid) => {
                let el = self.confirm_view(cx, cal, &uid);
                self.screen = Screen::Confirm(cal, uid);
                el
            }
            Screen::Detail(ev) => {
                let el = self.detail_view(cx, &ev);
                self.screen = Screen::Detail(ev);
                el
            }
            Screen::Accounts => {
                let el = self.accounts_view(cx);
                self.screen = Screen::Accounts;
                el
            }
            Screen::AddAccount(f) => {
                let el = self.add_view(cx, &f);
                self.screen = Screen::AddAccount(f);
                el
            }
            Screen::RemoveAccount(id) => {
                let el = self.remove_view(cx, &id);
                self.screen = Screen::RemoveAccount(id);
                el
            }
        }
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        if !self.synced && msg != Msg::Poll {
            self.sync(cx);
        }
        if msg != Msg::Poll {
            self.notice = None;
        }
        let content = Flow::Redraw(Change::Content);
        let screen = Flow::Redraw(Change::Screen);
        let now = Self::clock(cx).0;
        match msg {
            Msg::Close => return Flow::Exit(0),
            Msg::Redraw => return screen,
            Msg::Back => {
                return match self.screen {
                    Screen::Browse => Flow::Exit(0),
                    Screen::AddAccount(_) | Screen::RemoveAccount(_) => {
                        self.screen = Screen::Accounts;
                        screen
                    }
                    Screen::Accounts => {
                        self.screen = Screen::Browse;
                        screen
                    }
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
            Msg::PagePrev | Msg::PageNext => {
                let d: isize = if msg == Msg::PageNext { 1 } else { -1 };
                let page = if matches!(self.screen, Screen::Accounts) {
                    &mut self.acc_page
                } else {
                    &mut self.day_page
                };
                *page = (*page as isize + d).max(0) as usize;
                return content;
            }
            Msg::NewEvent => {
                self.open_new();
                return screen;
            }
            Msg::OpenEvent(cal, uid) => {
                return if self.open_event(cal, &uid) {
                    screen
                } else {
                    Flow::Stay
                };
            }
            Msg::Dismiss(i) => {
                if i < self.banner.len() {
                    self.banner.remove(i);
                }
                return content;
            }
            Msg::Poll => {
                // Test hook: settle (no worker running), then deliver one queued message.
                if let Some(p) = self.probe.clone() {
                    let changed = self.settle(cx);
                    let next = p.borrow_mut().inject.pop_front();
                    let flow = match next {
                        Some(m) => self.update(m, cx),
                        None => Flow::Stay,
                    };
                    return match flow {
                        Flow::Stay if changed => content,
                        f => f,
                    };
                }
                return if self.poll(cx) { content } else { Flow::Stay };
            }
            Msg::CancelEdit => {
                self.screen = Screen::Browse;
                return screen;
            }
            Msg::ConfirmDelete => {
                if let Screen::Confirm(cal, uid) = &self.screen {
                    let (cal, uid) = (*cal, uid.clone());
                    if let Err(e) = self.delete_event(cal, &uid) {
                        self.notify(format!("Could not delete: {e}"), now);
                    }
                }
                self.screen = Screen::Browse;
                return screen;
            }
            Msg::OpenAccounts
            | Msg::ToggleCal(_)
            | Msg::SyncNow(_)
            | Msg::AskRemove(_)
            | Msg::ConfirmRemove
            | Msg::WindowBack(_)
            | Msg::WindowForward(_)
            | Msg::AddAccount => {
                return self.accounts_msg(msg, now);
            }
            Msg::FormFocus(..) | Msg::FormToggleHttp | Msg::FormTest | Msg::FormAdd => {
                return self.form_msg(msg, now)
            }
            Msg::Key(_) if matches!(self.screen, Screen::AddAccount(_)) => {
                return self.form_msg(msg, now)
            }
            _ => {}
        }
        self.editor_msg(msg, now)
    }

    /// A USB keyboard: text into the focused field of the event editor or the account form
    /// (Enter, Backspace, arrows as the on-screen keyboard has them); elsewhere the default
    /// (page keys, Esc = Back).
    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        let field = match &self.screen {
            Screen::Edit(ed) => ed.focus != Focus::None,
            Screen::AddAccount(f) => f.focus.is_some(),
            _ => false,
        };
        if field && key.down {
            if let Some(k) = key.key_press() {
                return Some(Msg::Key(k));
            }
        }
        if !key.down {
            return None;
        }
        rosie_app::rosie_platform::nav_key(key.code, key.mods).and_then(|k| self.key(k, cx))
    }

    /// Keyboards come and go: redraw so the on-screen keyboard shows or hides.
    fn devices_changed(&mut self, _keyboards: u8, _pointers: u8, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Redraw)
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        let browse = matches!(self.screen, Screen::Browse);
        let paged = browse && self.mode == Mode::Agenda || matches!(self.screen, Screen::Accounts);
        match key {
            Key::PageForward if paged => Some(Msg::PageNext),
            Key::PageBack if paged => Some(Msg::PagePrev),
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
        let agenda = self.mode == Mode::Agenda;
        match dir {
            Dir::Left if agenda => Some(Msg::PageNext),
            Dir::Right if agenda => Some(Msg::PagePrev),
            Dir::Left => Some(Msg::Next),
            Dir::Right => Some(Msg::Prev),
            _ => None,
        }
    }

    fn tick(&mut self, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Poll)
    }

    fn tick_every(&self) -> Option<Duration> {
        // Fast while the first clock read or warm-up is pending, a worker runs or a test
        // has messages queued; else every 30 s.
        let queued = self
            .probe
            .as_ref()
            .is_some_and(|p| !p.borrow().inject.is_empty());
        Some(Duration::from_secs(
            if !self.synced || self.busy() || queued {
                1
            } else {
                POLL_SECS
            },
        ))
    }
}

impl CalApp {
    /// Editor messages (and `Save` for a new/edited event).
    fn editor_msg(&mut self, msg: Msg, now: i64) -> Flow {
        let content = Flow::Redraw(Change::Content);
        let screen = Flow::Redraw(Change::Screen);
        if msg == Msg::Save {
            let Screen::Edit(ed) = std::mem::replace(&mut self.screen, Screen::Browse) else {
                return Flow::Stay;
            };
            return match self.save_event(&ed) {
                Ok(()) => {
                    self.cursor = ed.date;
                    screen
                }
                Err(e) => {
                    self.notify(format!("Could not save: {e}"), now);
                    self.screen = Screen::Edit(ed);
                    content
                }
            };
        }
        let Screen::Edit(ed) = &mut self.screen else {
            return Flow::Stay;
        };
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
            Msg::CycleCalendar => ed.cycle_calendar(),
            Msg::AskDelete => {
                if let Some(b) = &ed.base {
                    self.screen = Screen::Confirm(ed.orig_cal, b.uid.clone());
                    return screen;
                }
            }
            _ => return Flow::Stay,
        }
        content
    }
}

/// Weekday of the first grid column, for documentation and tests.
pub fn first_weekday(cfg: &ViewConfig) -> Weekday {
    cfg.week_start
}
