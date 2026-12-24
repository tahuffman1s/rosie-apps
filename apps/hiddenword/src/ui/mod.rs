//! The app: state, messages and what each one does. Screens are in `views`.

pub mod demo;
mod views;
pub mod widgets;

use std::path::PathBuf;
use std::time::Duration;

use rosie_app::rosie_platform::Key;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::widget::{El, KeyPress, KeyboardState};
use rosie_app::{AppEnv, Ctx, Flow, RosieApp, TypedKey};

use crate::define::{self, Meaning};
use crate::game::{Game, State};
use crate::store::{Save, Stats};
use crate::words::{self, Rng, DAILY_LEN, LENGTHS};

/// 2024-01-01T00:00:00Z. A device clock before this was never set, and the day is not known.
const CLOCK_SET: i64 = 1_704_067_200;
/// Until the day is known, look soon; then only to notice midnight.
const FIRST_TICK: Duration = Duration::from_millis(250);
const TICK: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Game,
    Stats,
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Daily,
    Practice,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Close,
    /// Home key: leave.
    Quit,
    Back,
    /// Play the word of the day.
    Daily,
    /// Go on with the practice round, or start one.
    Practice,
    /// A new practice word.
    Next,
    Length(usize),
    ToggleHard,
    Stats,
    StatsTab(usize),
    Help,
    Key(KeyPress),
    ShowKeyboard,
    /// The day became known, or changed.
    Changed,
    Redraw,
}

pub struct WordApp {
    data: PathBuf,
    books: PathBuf,
    pub save: Save,
    pub screen: Screen,
    pub mode: Mode,
    /// The letters typed for the next guess.
    pub entry: String,
    /// Why the last guess was not taken.
    pub note: Option<String>,
    /// The meaning of the word of the round shown, once the round is over.
    pub meaning: Option<Meaning>,
    /// Whether a dictionary is installed (asked when a round ends).
    pub has_dictionary: bool,
    kb: KeyboardState,
    pub kb_open: bool,
    rng: Rng,
    /// Today (days since 1970-01-01, local); `None` while unknown or the clock is not set.
    pub today: Option<i64>,
    /// The clock has been read (it cannot be before the first tick or message).
    pub clock_read: bool,
    /// Tests and demo scenes: today is this day, whatever the clock says.
    fixed_day: Option<Option<i64>>,
    pub stats_tab: usize,
}

impl WordApp {
    pub fn from_env(env: &AppEnv) -> WordApp {
        WordApp::new(env, Rng::system())
    }

    pub fn new(env: &AppEnv, rng: Rng) -> WordApp {
        let data = env.data.clone();
        WordApp {
            save: Save::load(&data.join("state.json")),
            data,
            books: env.books.clone(),
            screen: Screen::Home,
            mode: Mode::Practice,
            entry: String::new(),
            note: None,
            meaning: None,
            has_dictionary: false,
            kb: KeyboardState::default(),
            kb_open: true,
            rng,
            today: None,
            clock_read: false,
            fixed_day: None,
            stats_tab: 0,
        }
    }

    /// Today is `day` (`None`: the clock is not set), whatever the clock says.
    pub fn fix_day(&mut self, day: Option<i64>) {
        self.fixed_day = Some(day);
        self.today = day;
        self.clock_read = true;
    }

    /// Read the day from the clock. True when it changed.
    fn read_clock(&mut self, cx: &mut Ctx) -> bool {
        let day = match self.fixed_day {
            Some(d) => d,
            None => {
                let clock = &cx.platform_mut().clock;
                let unix = clock.unix();
                (unix >= CLOCK_SET)
                    .then(|| (unix + i64::from(clock.utc_offset())).div_euclid(86_400))
            }
        };
        let changed = !self.clock_read || day != self.today;
        self.today = day;
        self.clock_read = true;
        changed
    }

    fn persist(&self) {
        self.save.save(&self.data.join("state.json"));
    }

    /// The round of the mode shown.
    pub fn game(&self) -> Option<&Game> {
        match self.mode {
            Mode::Daily => self.save.daily.as_ref(),
            Mode::Practice => self.save.practice.as_ref(),
        }
    }

    fn game_mut(&mut self) -> Option<&mut Game> {
        match self.mode {
            Mode::Daily => self.save.daily.as_mut(),
            Mode::Practice => self.save.practice.as_mut(),
        }
    }

    /// Today's round, if it was started.
    pub fn todays(&self) -> Option<&Game> {
        self.save
            .daily
            .as_ref()
            .filter(|g| g.day.is_some() && g.day == self.today)
    }

    /// The practice round that "Practice" goes on with: one of the chosen length.
    pub fn practice_going(&self) -> Option<&Game> {
        self.save
            .practice
            .as_ref()
            .filter(|g| g.len() == self.save.length && g.state() == State::Playing)
    }

    pub fn stats(&self, tab: usize) -> &Stats {
        if tab == 0 {
            &self.save.daily_stats
        } else {
            &self.save.practice_stats
        }
    }

    /// Show the round of `mode`, with what belongs to a finished one.
    fn open(&mut self, mode: Mode) -> Flow {
        self.mode = mode;
        self.entry.clear();
        self.note = None;
        self.kb = KeyboardState::default();
        self.kb_open = true;
        self.meaning = None;
        self.look_up();
        self.screen = Screen::Game;
        Flow::Redraw(Change::Screen)
    }

    /// The meaning of the hidden word, when the round is over.
    fn look_up(&mut self) {
        let Some(word) = self
            .game()
            .filter(|g| g.state() != State::Playing)
            .map(|g| g.answer.clone())
        else {
            return;
        };
        self.has_dictionary = define::available(&self.books);
        self.meaning = define::define(&self.books, &word);
    }

    fn new_practice(&mut self) -> Flow {
        let last = self
            .save
            .practice
            .as_ref()
            .map_or(String::new(), |g| g.answer.clone());
        let word = words::random(self.save.length, &mut self.rng, &last);
        self.save.practice = Some(Game::new(word, None));
        self.persist();
        self.open(Mode::Practice)
    }

    fn submit(&mut self) -> Flow {
        let (word, hard) = (self.entry.clone(), self.save.hard);
        let Some(game) = self.game_mut() else {
            return Flow::Stay;
        };
        let result = game.guess(&word, hard);
        let after = game.clone();
        match result {
            Err(why) => {
                let text = why.text();
                if self.note.as_deref() == Some(text.as_str()) {
                    return Flow::Stay;
                }
                self.note = Some(text);
                Flow::Redraw(Change::Content)
            }
            Ok(state) => {
                self.entry.clear();
                self.note = None;
                let over = state != State::Playing;
                if over {
                    match self.mode {
                        Mode::Daily => self.save.daily_stats.record(&after),
                        Mode::Practice => self.save.practice_stats.record(&after),
                    }
                    self.look_up();
                }
                self.persist();
                Flow::Redraw(if over {
                    Change::Screen
                } else {
                    Change::Content
                })
            }
        }
    }

    fn key_press(&mut self, key: KeyPress) -> Flow {
        let Some(len) = self
            .game()
            .filter(|g| g.state() == State::Playing)
            .map(Game::len)
        else {
            return Flow::Stay;
        };
        match key {
            KeyPress::Char(c) | KeyPress::Literal(c) => {
                // Keeps the one-shot shift of a keyboard drawn by the app in step.
                let was = self.kb;
                self.kb.apply(key, &mut String::new());
                if !c.is_ascii_alphabetic() || self.entry.len() >= len {
                    return if self.kb == was {
                        Flow::Stay
                    } else {
                        Flow::Redraw(Change::Typing)
                    };
                }
                self.entry.push(c.to_ascii_lowercase());
                self.note = None;
                Flow::Redraw(Change::Typing)
            }
            KeyPress::Backspace => {
                if self.entry.pop().is_none() && self.note.is_none() {
                    return Flow::Stay;
                }
                self.note = None;
                Flow::Redraw(Change::Typing)
            }
            KeyPress::Enter => self.submit(),
            KeyPress::Shift | KeyPress::Symbols | KeyPress::Letters => {
                self.kb.apply(key, &mut String::new());
                Flow::Redraw(Change::Typing)
            }
            KeyPress::Hide => {
                self.kb_open = false;
                Flow::Redraw(Change::Screen)
            }
            KeyPress::Space | KeyPress::Left | KeyPress::Right => Flow::Stay,
        }
    }

    /// Whether letters are being taken: a round is on screen and not over.
    pub fn playing(&self) -> bool {
        self.screen == Screen::Game && self.game().is_some_and(|g| g.state() == State::Playing)
    }

    fn back(&mut self) -> Flow {
        match self.screen {
            Screen::Home => Flow::Exit(0),
            _ => {
                self.screen = Screen::Home;
                Flow::Redraw(Change::Screen)
            }
        }
    }
}

impl RosieApp for WordApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        self.main_view(cx)
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        self.read_clock(cx);
        match msg {
            Msg::Quit => Flow::Exit(0),
            Msg::Close | Msg::Back => self.back(),
            Msg::Daily => {
                let Some(day) = self.today else {
                    return Flow::Stay;
                };
                if self.todays().is_none() {
                    self.save.daily = Some(Game::new(words::daily(day), Some(day)));
                    self.persist();
                }
                self.open(Mode::Daily)
            }
            Msg::Practice if self.practice_going().is_some() => self.open(Mode::Practice),
            Msg::Practice | Msg::Next => self.new_practice(),
            Msg::Length(i) => {
                let len = LENGTHS[i.min(LENGTHS.len() - 1)];
                if len == self.save.length {
                    return Flow::Stay;
                }
                self.save.length = len;
                self.persist();
                Flow::Redraw(Change::Content)
            }
            Msg::ToggleHard => {
                self.save.hard = !self.save.hard;
                self.persist();
                Flow::Redraw(Change::Content)
            }
            Msg::Stats => {
                self.stats_tab = if self.screen == Screen::Game && self.mode == Mode::Practice {
                    1
                } else {
                    0
                };
                self.screen = Screen::Stats;
                Flow::Redraw(Change::Screen)
            }
            Msg::StatsTab(i) => {
                self.stats_tab = i.min(1);
                Flow::Redraw(Change::Content)
            }
            Msg::Help => {
                self.screen = Screen::Help;
                Flow::Redraw(Change::Screen)
            }
            Msg::Key(k) => self.key_press(k),
            Msg::ShowKeyboard => {
                self.kb_open = true;
                Flow::Redraw(Change::Screen)
            }
            Msg::Changed => Flow::Redraw(Change::Content),
            Msg::Redraw => Flow::Redraw(Change::Screen),
        }
    }

    /// A USB keyboard types the guess.
    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        if !key.down {
            return None;
        }
        if self.playing() {
            if let Some(k) = key.key_press() {
                return Some(Msg::Key(k));
            }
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
            Key::Enter if self.playing() => Some(Msg::Key(KeyPress::Enter)),
            _ => None,
        }
    }

    fn tick(&mut self, cx: &mut Ctx) -> Option<Msg> {
        // The start screen says how today's word stands: draw it again when the day is
        // first known and it says something else, and when the day changes.
        let first = !self.clock_read;
        let changed = self.read_clock(cx);
        let shows = self.screen == Screen::Home
            && (!first || self.today.is_none() || self.todays().is_some());
        (changed && shows).then_some(Msg::Changed)
    }

    fn tick_every(&self) -> Option<Duration> {
        // Never None: the SDK only keeps ticking an app that ticked from the start.
        Some(if self.clock_read { TICK } else { FIRST_TICK })
    }
}

/// The length of the word of the day, for the screens.
pub const DAILY: usize = DAILY_LEN;
