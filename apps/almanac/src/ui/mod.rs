//! The app: state, messages and what each one does. Screens are in `views`.

pub mod demo;
mod views;
pub mod widgets;

use std::path::PathBuf;
use std::time::Duration;

use rosie_app::rosie_platform::Key;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::widget::El;
use rosie_app::{AppEnv, Ctx, Flow, RosieApp, TypedKey};

use crate::day::{month_of, DAY};
use crate::places::PLACES;
use crate::store::Save;

/// 2024-01-01T00:00:00Z. A device clock before this was never set, and the day is not known.
const CLOCK_SET: i64 = 1_704_067_200;
/// Until the time is known, look soon; then to notice midnight and move the sun along.
const FIRST_TICK: Duration = Duration::from_millis(250);
const TICK: Duration = Duration::from_secs(30);
/// The page is drawn again this often, in seconds, while it shows where the sun is now.
const SUN_MOVES: i64 = 1800;
/// How many days from today can be turned to: the formulas are good for longer, but not
/// checked there.
const FAR: i64 = 20 * 365;
/// Places on a page of the list.
pub const PER_PAGE: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Day,
    Month,
    Places,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Back,
    /// Home key: leave.
    Quit,
    /// A day or a month (or a page of places) back or on.
    Turn(i64),
    Today,
    /// Show this day.
    Show(i64),
    Month,
    Places,
    Pick(usize),
    /// The time became known, or moved on.
    Changed,
    Redraw,
}

pub struct AlmanacApp {
    data: PathBuf,
    pub save: Save,
    pub screen: Screen,
    /// Unix seconds and the clock's offset from UTC; `None` while unknown or not set.
    pub now: Option<(i64, i32)>,
    pub clock_read: bool,
    /// Tests and demo scenes: the time, whatever the clock says.
    fixed: Option<Option<(i64, i32)>>,
    /// The day shown, in days from today.
    pub ahead: i64,
    /// The month shown, in months from the one of the day shown.
    pub month: i64,
    pub page: usize,
}

impl AlmanacApp {
    pub fn from_env(env: &AppEnv) -> AlmanacApp {
        let data = env.data.clone();
        AlmanacApp {
            save: Save::load(&data.join("state.json")),
            data,
            screen: Screen::Day,
            now: None,
            clock_read: false,
            fixed: None,
            ahead: 0,
            month: 0,
            page: 0,
        }
    }

    /// It is `now` (`None`: the clock is not set), whatever the clock says.
    pub fn fix_now(&mut self, now: Option<(i64, i32)>) {
        self.fixed = Some(now);
        self.now = now;
        self.clock_read = true;
    }

    /// Read the clock. True when what is on screen no longer fits it.
    fn read_clock(&mut self, cx: &mut Ctx) -> bool {
        let now = self.fixed.unwrap_or_else(|| {
            let clock = &cx.platform_mut().clock;
            let unix = clock.unix();
            (unix >= CLOCK_SET).then(|| (unix, clock.utc_offset()))
        });
        let shown = |n: Option<(i64, i32)>| n.map(|(t, o)| (t.div_euclid(SUN_MOVES), o));
        let changed = !self.clock_read || shown(now) != shown(self.now);
        if changed {
            self.now = now;
        }
        self.clock_read = true;
        changed
    }

    /// Today, in days since 1970-01-01.
    pub fn today(&self) -> Option<i64> {
        self.now.map(|(t, o)| (t + i64::from(o)).div_euclid(DAY))
    }

    pub fn day(&self) -> Option<i64> {
        self.today().map(|d| d + self.ahead)
    }

    fn go(&mut self, screen: Screen) -> Flow {
        self.screen = screen;
        Flow::Redraw(Change::Screen)
    }

    fn turn(&mut self, by: i64) -> Flow {
        match self.screen {
            Screen::Day => {
                let to = (self.ahead + by).clamp(-FAR, FAR);
                if self.now.is_none() || to == self.ahead {
                    return Flow::Stay;
                }
                self.ahead = to;
            }
            Screen::Month => {
                let (Some(today), Some(day)) = (self.today(), self.day()) else {
                    return Flow::Stay;
                };
                if (month_of(day, self.month + by).0 - today).abs() > FAR {
                    return Flow::Stay;
                }
                self.month += by;
            }
            Screen::Places => {
                let last = (PLACES.len() - 1) / PER_PAGE;
                let to = (self.page as i64 + by).clamp(0, last as i64) as usize;
                if to == self.page {
                    return Flow::Stay;
                }
                self.page = to;
            }
        }
        Flow::Redraw(Change::Screen)
    }
}

impl RosieApp for AlmanacApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        self.main_view(cx)
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        self.read_clock(cx);
        match msg {
            Msg::Quit => Flow::Exit(0),
            Msg::Back if self.screen == Screen::Day => Flow::Exit(0),
            Msg::Back => self.go(Screen::Day),
            Msg::Turn(by) => self.turn(by),
            Msg::Today => {
                self.ahead = 0;
                self.month = 0;
                Flow::Redraw(Change::Screen)
            }
            Msg::Show(day) => {
                let Some(today) = self.today() else {
                    return Flow::Stay;
                };
                self.ahead = (day - today).clamp(-FAR, FAR);
                self.go(Screen::Day)
            }
            Msg::Month => {
                self.month = 0;
                self.go(Screen::Month)
            }
            Msg::Places => {
                // Open where the place chosen is.
                let at = self
                    .save
                    .place()
                    .and_then(|p| PLACES.iter().position(|q| q == p))
                    .unwrap_or(0);
                self.page = at / PER_PAGE;
                self.go(Screen::Places)
            }
            Msg::Pick(i) => {
                let Some(p) = PLACES.get(i) else {
                    return Flow::Stay;
                };
                self.save.place = Some(p.name.into());
                self.save.save(&self.data.join("state.json"));
                self.go(Screen::Day)
            }
            Msg::Changed => Flow::Redraw(Change::Content),
            Msg::Redraw => Flow::Redraw(Change::Screen),
        }
    }

    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        if !key.down {
            return None;
        }
        rosie_app::rosie_platform::nav_key(key.code, key.mods).and_then(|k| self.key(k, cx))
    }

    fn devices_changed(&mut self, _keyboards: u8, _pointers: u8, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Redraw)
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        match key {
            Key::Back => Some(Msg::Back),
            Key::Home => Some(Msg::Quit),
            Key::PageForward => Some(Msg::Turn(1)),
            Key::PageBack => Some(Msg::Turn(-1)),
            _ => None,
        }
    }

    fn tick(&mut self, cx: &mut Ctx) -> Option<Msg> {
        let day = self.today();
        let changed = self.read_clock(cx);
        // Only today's page shows the time; the others change with the date.
        let shows = self.screen == Screen::Day && self.ahead == 0
            || self.screen != Screen::Places && self.today() != day;
        (changed && shows).then_some(Msg::Changed)
    }

    fn tick_every(&self) -> Option<Duration> {
        // Never None: the SDK only keeps ticking an app that ticked from the start.
        Some(if self.clock_read { TICK } else { FIRST_TICK })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day::{day_number, unix};

    #[test]
    fn days_and_months_are_turned() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().to_string_lossy().to_string();
        let env = AppEnv::from_lookup(move |k| (k == "ROSIE_APP_DATA").then(|| root.clone()));
        let mut app = AlmanacApp::from_env(&env);
        assert!(matches!(app.turn(1), Flow::Stay), "the day is not known");
        // Late in the evening in New York it is the next day in UTC.
        app.fix_now(Some((unix(2026, 12, 22, 3, 0), -5 * 3600)));
        assert_eq!(app.day(), Some(day_number(2026, 12, 21)));
        app.turn(1);
        app.turn(1);
        app.turn(-1);
        assert_eq!(app.day(), Some(day_number(2026, 12, 22)));
        app.turn(i64::from(i32::MAX));
        assert_eq!(app.ahead, FAR);
        assert!(matches!(app.turn(1), Flow::Stay));
        app.ahead = 0;
        app.screen = Screen::Month;
        app.turn(1);
        assert_eq!((app.month, app.ahead), (1, 0));
        app.screen = Screen::Places;
        assert!(matches!(app.turn(-1), Flow::Stay));
        for _ in 0..50 {
            app.turn(1);
        }
        assert_eq!(app.page, (PLACES.len() - 1) / PER_PAGE);
    }
}
