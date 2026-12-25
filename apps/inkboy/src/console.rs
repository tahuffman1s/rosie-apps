//! The console: everything happens on its own screen. It switches on, shows the games on
//! the reader as a shelf of boxes, plays one, and pauses into menus drawn on the same
//! screen, over the game: save files, the rewind, the options.
//!
//! The screen is the game's picture size (`lcd`) and goes to the panel the way the game's
//! picture does (`play::Show`): a menu is a picture like any other, so nothing flashes
//! when the game pauses or goes on.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use rosie_app::game::{GameScreen, Options};
use rosie_app::rosie_platform::{retry_busy, Event, Key, TouchPhase, Waveform};
use rosie_app::rosie_ui::canvas::{Canvas, GreyImage};
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::{AppEnv, Ctx};

use crate::art::{self, Art};
use crate::cheats;
use crate::core::{H, W};
use crate::keys;
use crate::lcd::{self, Lcd, SH, SW};
use crate::machine::button;
use crate::meta;
use crate::pad::{self, Hit, Led};
use crate::phone;
use crate::pixel;
use crate::play::{pressed, typed_button, Pace, Pic, Session, Show, FRAME_US, KEYS, TILE};
use crate::popup::{self, Popup};
use crate::retro;
use crate::shelf::{self, Game, Meta, Own, Saves, Settings, SLOTS, SPEEDS};
use rosie_app::rosie_ui::theme::{INK, PAPER};

/// (With no button touched for the options' PAUSE AFTER the game is paused, to spare the
/// battery.)
const KEEP_EVERY_US: u64 = 60 * 1_000_000;
/// How long the shelf takes to slide by one box (ms).
const SLIDE_MS: u64 = SLIDE_STEPS * SLIDE_STEP_MS;
/// It goes in steps a little apart: each step is drawn whole on the panel before the next
/// (a tile changes at most every 120 ms), so no box is ever drawn half in one place and
/// half in the next.
mod extras;
mod keepsakes;
mod options;
mod shelves;
mod widgets;
pub use options::{help, wrap, Page};

/// How long the rewind's effect shows after a step back, and how often it changes (ms).
const SCRUB_MS: u64 = 600;
const SCRUB_STEP_MS: u64 = 120;
const SLIDE_STEPS: u64 = 4;
const SLIDE_STEP_MS: u64 = 130;
/// Switching on: the light, then the name coming down, then the shelf (ms).
const BOOT_MS: u64 = 1700;
/// A game slower than nine tenths of its speed for this long (us) is offered SPEEDY.
const SLOW_US: u64 = 20_000_000;
/// The power light says the battery is low from this much of it left (percent).
const LOW_BATTERY: u8 = 15;
/// A game starts with the same intro as the console (as long, [`BOOT_MS`]); a colour
/// game's lasts this long, while "COLOR" comes in.
const START_MS: u64 = 2100;
/// An Advance game's intro: a light runs along and leaves the name behind it, bursts, and
/// "ADVANCE" comes in under it.
const ADVANCE_MS: u64 = 2300;
/// The intro moves in steps of this long (ms): what the panel's quick mode takes, so that
/// every step is seen whole and none is lost on the way.
const INTRO_STEP_MS: u64 = 120;
/// The rewind key held (the options' REWIND KEY: HOLD) steps back after this long, this
/// often (ms): a moment is half a second of the game, so it runs back at more than twice
/// the game's speed.
const REWIND_HOLD_AFTER_MS: u64 = 300;
const REWIND_HOLD_EVERY_MS: u64 = 200;
/// A direction held repeats after this long, this often (ms).
const REPEAT_AFTER_MS: u64 = 400;
const REPEAT_EVERY_MS: u64 = 140;
/// The power light blinks while the game is paused, this often (ms), for five minutes;
/// otherwise it beats, dimming for a moment every so often (ms).
const BLINK_MS: u64 = 700;
const BLINK_FOR_MS: u64 = 5 * 60_000;
const BEAT_MS: u64 = 2400;
const BEAT_DIM_MS: u64 = 300;
/// A button tapped is drawn down for this long at least (ms).
const TAP_MS: u64 = 120;

/// What is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Switching on.
    Boot,
    /// A game starting: the console's intro again.
    Start,
    /// The games, as boxes.
    Shelf,
    Play,
    /// The game paused.
    Menu,
    /// The save files: to save into (`true`) or to load from.
    Slots(bool),
    Options,
    /// "Start over?"
    Restart,
    /// Going back in time: the moment shown.
    Rewind(usize),
    /// What is known about the game in the middle of the shelf.
    Info,
    /// The game's cheats, to switch on and off.
    Cheats,
    /// The game's achievements.
    Achievements,
    /// Logging in to RetroAchievements: the name and password typed on a grid of letters.
    Login,
    /// The screenshots taken, one at a time: the one shown (the newest is the first).
    Album(usize),
    /// The questions of the first start: which one.
    Hello(u8),
    /// A game that runs slowly: whether it should be made quicker.
    Notice,
    /// What has been played, as a card.
    Card,
    /// A frame of the player's own, being drawn with a finger.
    Doodle,
}

/// What the player asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Up,
    Down,
    Left,
    Right,
    /// Page keys: the next and the one before, whatever the screen.
    Next,
    Prev,
    A,
    B,
    Start,
    Select,
    Menu,
    Fast,
    /// The rewind key: into the rewind, or a step further back in it.
    Rewind,
    /// The game in the middle of the shelf a favourite, or not.
    Fav,
    /// A finger on the screen, at this dot, first down (`false`) or moving.
    Touch(i32, i32, bool),
    /// A letter typed (a keyboard's, or the grid's).
    Char(char),
    /// The letter before the cursor rubbed out.
    Del,
}

/// What a place on the screen does when touched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Act(Act),
    /// A row of a list: chosen.
    Row(usize),
    /// The rewind's bar: the moment under the finger.
    Bar,
    /// A step of the DARKNESS slider.
    Shade(u8),
    /// A page of the options.
    Tab(usize),
    /// An order of the shelf.
    Sort(shelf::Sort),
    /// A spine under the shelf: the box at this place of it.
    Jump(usize),
    /// A choice of a row of the options: the row, the choice.
    Pick(usize, usize),
    /// A key of the login grid.
    Key(usize),
    /// A field of the login: the name (0) or the password.
    Field(usize),
}

/// What comes of an act.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Go {
    Stay,
    /// Play (again): the game runs from now.
    Play,
    Exit,
}

/// Why the console stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Exit,
    /// The sim's script is used up: the screen stays as it is, for the screenshot.
    ScriptEnd,
}

pub struct Console {
    pub data: PathBuf,
    books: PathBuf,
    pub settings: Settings,
    /// While a game is open: the options every other game has (see [`Own`]), `settings`
    /// holding this game's.
    shelf_options: Option<Own>,
    /// RESET was chosen once on this page: chosen again, it is done.
    reset_armed: Option<Page>,
    /// The page of the options shown.
    pub page: Page,
    pub games: Vec<Game>,
    /// The game in the middle of the shelf.
    pub at: usize,
    pub mode: Mode,
    /// The row chosen in a list.
    pub cursor: usize,
    pub session: Option<Session>,
    /// Something to say, over everything, until a button.
    pub note: Option<String>,
    /// The game's picture when it paused: behind its menus.
    paused: Vec<u8>,
    /// The pictures of the save files, while they are shown.
    slot_shots: Vec<Option<Vec<u8>>>,
    boxes: HashMap<String, Art>,
    boxes_rx: Option<Receiver<(String, Art)>>,
    /// The boxes were asked for (since the games were last looked for).
    boxes_asked: bool,
    metas: HashMap<String, Meta>,
    /// What is known about games (by key): from the file, then from the database.
    infos: HashMap<String, meta::News>,
    /// The game's cheats being looked for.
    cheat_rx: Option<Receiver<cheats::Found>>,
    /// Logged in to RetroAchievements.
    pub ra: Option<retro::Login>,
    /// The game whose achievements are asked for, and what comes of it.
    ra_for: Option<String>,
    ra_rx: Option<Receiver<retro::News>>,
    ra_set: Option<retro::Set>,
    /// What the server said, when it said no; or that the game has none.
    ra_note: Option<String>,
    pub badges: HashMap<String, GreyImage>,
    /// Boxes to pop up over the game, in turn.
    pub popups: VecDeque<Popup>,
    /// The login being typed.
    form: LoginForm,
    login_rx: Option<Receiver<Result<retro::Login, String>>>,
    /// In the simulator: nothing from the net.
    pub sim: bool,
    /// The game being looked up, and what comes of it.
    info_rx: Option<(String, Receiver<meta::News>)>,
    /// The shelf is sliding: from which side, since when (ms).
    slide: Option<(i32, u64)>,
    /// When it was switched on (ms).
    pub boot_ms: u64,
    /// When the rewind last stepped back (ms): its effect shows a little while.
    scrub: u64,
    /// The screen needs drawing again.
    dirty: bool,
    targets: Vec<((i32, i32, i32, i32), Target)>,
    /// The time, as the reader's clock has it (s).
    pub unix: i64,
    /// The screenshots in the books folder, the newest first.
    album: Vec<PathBuf>,
    /// The one of them last shown, read from its file.
    album_img: Option<(usize, GreyImage)>,
    /// The RECORDS page's rows, added up when it is opened.
    /// Whole hours the open game had been played when last looked at: a round number
    /// reached while playing is told (see [`MILESTONES`]).
    hours: u64,
    /// How far into [`CODE`] the buttons pressed on the shelf are.
    code: usize,
    /// The console's front is to be drawn again (the buttons moved to the other hand).
    pub redraw_front: bool,
    /// While a game is open: whether what the options change is kept for it alone.
    own: bool,
    /// The button last pressed in the options, for the little console of BUTTONS.
    pressed: u16,
    /// How long every game together has been played (s), added up with the shelf.
    total_s: u64,
    /// What is in the middle of the shelf (`at` is its game, when it is one), and which
    /// shelf of the bookcase is shown.
    item: shelves::Item,
    row: usize,
    /// A direction held on the shelf: which, for how many boxes, and when last (ms).
    run: (i32, u32, u64),
    /// The pictures of the moments games were left at (by key), as they are read.
    moments: HashMap<String, Option<Vec<u8>>>,
    /// A game was chosen: its box goes down into the shelf, since when (ms).
    sinking: Option<u64>,
    /// How far the reader's clock is from UTC (s).
    pub utc_offset: i64,
    /// When each screenshot of the album was taken, and those read from their files.
    album_when: Vec<i64>,
    album_imgs: Vec<(usize, GreyImage)>,
    /// The album shows one screenshot as large as fits, not the strip.
    album_full: bool,
    /// The reader's battery is nearly empty: the power light says so.
    pub low_battery: bool,
    /// This start is one of the rare ones with more sparkles.
    pub rare: bool,
    /// The reader goes to sleep: the screen is the poster of the game left.
    pub poster: bool,
    /// The frame the player draws (see `pad::set_doodle`).
    doodle: Vec<u8>,
}

/// Hours played of a game that are told with a box over it as they are reached.
const MILESTONES: [u64; 8] = [1, 2, 5, 10, 25, 50, 100, 200];

/// Pressed on the shelf, the console switches on again with all its sparkles.
const CODE: [Act; 10] = [
    Act::Up,
    Act::Up,
    Act::Down,
    Act::Down,
    Act::Left,
    Act::Right,
    Act::Left,
    Act::Right,
    Act::B,
    Act::A,
];

fn now_label(then: i64, now: i64) -> String {
    let ago = (now - then).max(0);
    match ago {
        0..=59 => "JUST NOW".into(),
        60..=3599 => format!("{} MIN AGO", ago / 60),
        3600..=86_399 => format!("{} HR AGO", ago / 3600),
        86_400..=172_799 => "YESTERDAY".into(),
        _ => format!("{} DAYS AGO", ago / 86_400),
    }
}

/// A login being typed.
#[derive(Default)]
struct LoginForm {
    user: String,
    pass: String,
    /// The name (0) or the password (1).
    field: usize,
    kb: keys::Keyboard,
    status: Option<String>,
    /// The QR code shows (logging in with a phone), not the keyboard.
    phone: bool,
    /// The page the phone logs in on, while it is served, and its address.
    server: Option<phone::Server>,
    url: Option<String>,
}

/// Where the cheats' rows start, and how tall each is (dots).
const CHEATS_TOP: i32 = 98;
const CHEAT_ROW: i32 = 70;

/// A file's size: "8 MB", "512 KB".
fn size_label(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        let tenths = bytes * 10 / (1 << 20);
        if tenths.is_multiple_of(10) {
            format!("{} MB", tenths / 10)
        } else {
            format!("{}.{} MB", tenths / 10, tenths % 10)
        }
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

fn played_label(seconds: u64) -> String {
    let (h, m) = (seconds / 3600, seconds / 60 % 60);
    match (h, m) {
        (0, m) => format!("{m}M"),
        (h, m) => format!("{h}H {m:02}M"),
    }
}

impl Console {
    pub fn from_env(env: &AppEnv) -> Console {
        let mut con = Console {
            data: env.data.clone(),
            books: env.books.clone(),
            settings: {
                let s = Settings::load(&env.data);
                crate::machine::set_recompile(s.recompile, s.recompile_check);
                crate::machine::set_tuning(s.fast, s.half_lines, s.no_waits);
                crate::machine::set_timed(s.speed_view == 3);
                crate::machine::set_shade(s.shade);
                crate::machine::set_greys(s.greys);
                crate::machine::set_contrast(s.contrast);
                crate::play::set_rewind(s.rewind_s);
                pad::set_sharp(s.sharp);
                pad::set_lefty(s.lefty);
                s
            },
            shelf_options: None,
            page: Page::Picture,
            games: Vec::new(),
            at: 0,
            mode: Mode::Boot,
            cursor: 0,
            session: None,
            note: None,
            reset_armed: None,
            paused: vec![255; W * H],
            slot_shots: Vec::new(),
            boxes: HashMap::new(),
            boxes_rx: None,
            boxes_asked: false,
            metas: HashMap::new(),
            infos: HashMap::new(),
            cheat_rx: None,
            ra: retro::load_login(&env.data),
            ra_for: None,
            ra_rx: None,
            ra_set: None,
            ra_note: None,
            badges: HashMap::new(),
            popups: VecDeque::new(),
            album: Vec::new(),
            album_img: None,
            hours: 0,
            code: 0,
            redraw_front: false,
            own: false,
            pressed: 0,
            total_s: 0,
            item: shelves::Item::Game(0),
            row: 0,
            run: (0, 0, 0),
            moments: HashMap::new(),
            sinking: None,
            utc_offset: 0,
            album_when: Vec::new(),
            album_imgs: Vec::new(),
            album_full: false,
            low_battery: false,
            rare: false,
            poster: false,
            doodle: Vec::new(),
            form: LoginForm::default(),
            login_rx: None,
            sim: false,
            info_rx: None,
            slide: None,
            boot_ms: 0,
            scrub: 0,
            dirty: true,
            targets: Vec::new(),
            unix: 0,
        };
        con.rescan();
        con
    }

    /// The games on the reader; the shelf at the game played last.
    pub fn rescan(&mut self) {
        self.games = shelf::scan(&self.books);
        // The room that comes with the console is always there to play.
        self.games.push(Game::practice());
        self.metas.clear();
        self.moments.clear();
        self.order();
        self.at = self
            .settings
            .last
            .as_ref()
            .and_then(|k| self.games.iter().position(|g| &g.key == k))
            .unwrap_or(0);
        self.boxes_rx = None;
        self.boxes_asked = false;
        self.item = shelves::Item::Game(self.at);
        self.row = usize::MAX;
        self.place();
        self.find_album();
    }

    /// The shelf put in the order asked for, the game in the middle kept there.
    fn order(&mut self) {
        let keep = self.games.get(self.at).map(|g| g.key.clone());
        let metas: HashMap<String, Meta> = self
            .games
            .clone()
            .iter()
            .map(|g| (g.key.clone(), self.meta(&g.key)))
            .collect();
        shelf::order(
            &mut self.games,
            self.settings.sort,
            &self.settings.favourites,
            |g| metas.get(&g.key).cloned().unwrap_or_default(),
        );
        if let Some(k) = keep {
            self.at = self.games.iter().position(|g| g.key == k).unwrap_or(0);
        }
        self.total_s = metas.values().map(|m| m.seconds).sum();
        self.place();
    }

    /// The options written down: a game's own while it is open (see [`Own`]).
    fn save_settings(&mut self) {
        // What a game's options change is every game's, unless it is kept for it alone.
        if self.session.is_some() && !self.own {
            self.shelf_options = Some(Own::of(&self.settings));
        }
        let game = self
            .session
            .as_ref()
            .map(|s| s.game.key.as_str())
            .zip(self.shelf_options);
        self.settings.save_for(&self.data, game);
    }

    /// The recompiler and the shades as the options have them now.
    pub fn apply_options(&self) {
        crate::machine::set_recompile(self.settings.recompile, self.settings.recompile_check);
        crate::machine::set_tuning(
            self.settings.fast,
            self.settings.half_lines,
            self.settings.no_waits,
        );
        crate::machine::set_timed(self.settings.speed_view == 3);
        crate::machine::set_shade(self.settings.shade);
        crate::machine::set_greys(self.settings.greys);
        crate::machine::set_contrast(self.settings.contrast);
        crate::play::set_rewind(self.settings.rewind_s);
        pad::set_sharp(self.settings.sharp);
        pad::set_frame(self.settings.frame);
        pad::set_shell((self.settings.shell as usize).min(self.shells().len() - 1) as u8);
        pad::set_lefty(self.settings.lefty);
        pad::set_four(self.settings.four_greys);
        crate::play::set_motion(
            self.settings.quick_looks,
            self.settings.sixty,
            self.settings.by_speed,
            self.settings.run_ahead,
        );
        crate::play::set_direct(self.settings.direct);
    }

    /// The game in the middle of the shelf a favourite, or not.
    fn toggle_favourite(&mut self) {
        let Some(key) = self.games.get(self.at).map(|g| g.key.clone()) else {
            return;
        };
        if !self.settings.favourites.remove(&key) {
            self.settings.favourites.insert(key);
        }
        self.save_settings();
        self.order();
        self.dirty = true;
    }

    fn meta(&mut self, key: &str) -> Meta {
        let data = &self.data;
        self.metas
            .entry(key.to_string())
            .or_insert_with(|| Saves::new(data, key).meta())
            .clone()
    }

    /// Start the game in the middle of the shelf: its intro first.
    fn open(&mut self, now_ms: u64) -> Go {
        let Some(game) = self.games.get(self.at).cloned() else {
            return Go::Stay;
        };
        match Session::open(&game, &self.data, self.unix) {
            Ok(s) => {
                self.hours = s.played_seconds() / 3600;
                self.session = Some(s);
                // Its own options, if it has any.
                self.shelf_options = Some(Own::of(&self.settings));
                self.own = false;
                if let Some(own) = self.settings.games.get(&game.key).copied() {
                    own.put(&mut self.settings);
                    self.own = true;
                    self.apply_options();
                }
                self.settings.last = Some(game.key);
                // Played today.
                let day = (self.unix + self.utc_offset).div_euclid(86_400);
                self.settings.days.insert(day);
                self.settings.days.retain(|d| *d > day - 62);
                self.save_settings();
                self.go(Mode::Start);
                // Its box goes down into the shelf first, then the intro.
                self.sinking = Some(now_ms);
                self.boot_ms = now_ms + SLIDE_MS;
                Go::Stay
            }
            Err(why) => {
                self.note = Some(why);
                Go::Stay
            }
        }
    }

    /// The game pauses: its menu, over its picture.
    /// Into the rewind, at now.
    pub fn open_rewind(&mut self) {
        if self.settings.rewind_s == 0 {
            self.note = Some("The rewind tape is off. See OPTIONS, CONSOLE.".into());
            return;
        }
        let Some(s) = self.session.as_mut() else {
            return;
        };
        s.remember();
        let last = s.rewind.len() - 1;
        self.go(Mode::Rewind(last));
    }

    pub fn pause(&mut self) {
        if let Some(s) = self.session.as_mut() {
            self.paused = s.shot();
            s.keep(self.unix);
        }
        self.go(Mode::Menu);
    }

    pub fn go(&mut self, mode: Mode) {
        self.mode = mode;
        self.cursor = 0;
        self.reset_armed = None;
        self.dirty = true;
        if let Mode::Slots(_) = mode {
            self.slot_shots = (0..SLOTS)
                .map(|n| self.session.as_ref().and_then(|s| s.slot_shot(n)))
                .collect();
        }
    }

    /// Back to the shelf: the game was kept when it paused.
    fn leave(&mut self) {
        self.save_settings();
        if let Some(mut s) = self.session.take() {
            s.keep(self.unix);
            self.metas.remove(&s.game.key);
            self.moments.remove(&s.game.key);
        }
        // The options are every game's again.
        if let Some(shelf) = self.shelf_options.take() {
            shelf.put(&mut self.settings);
            self.apply_options();
        }
        // Played now: the shelf's order may change ("recent").
        self.order();
        self.go(Mode::Shelf);
    }

    /// The turbo toggles, A's and B's.
    pub fn turbo(&self) -> [bool; 2] {
        [self.settings.turbo_a, self.settings.turbo_b]
    }

    /// SHADES at a step.
    fn set_shade(&mut self, step: u8) {
        self.settings.shade = step.min(crate::machine::SHADES - 1);
        crate::machine::set_shade(self.settings.shade);
        self.repaint_paused();
    }

    /// Whether the options show the game's picture as it is, to try the picture's options
    /// on: an Advance game's PICTURE page.
    fn tries_picture(&self) -> bool {
        self.mode == Mode::Options
            && self.page == Page::Picture
            && self.session.as_ref().is_some_and(|s| s.game.advance)
    }

    /// The paused game's picture made again, as the picture's options have it now.
    fn repaint_paused(&mut self) {
        if let Some(s) = self.session.as_ref() {
            self.paused = s.shot();
        }
    }

    /// The screenshots in the books folder, looked for again: the newest first.
    pub fn find_album(&mut self) {
        let mut found: Vec<(std::time::SystemTime, PathBuf)> =
            std::fs::read_dir(self.books.join("Screenshots"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")))
                .map(|p| {
                    (
                        p.metadata()
                            .and_then(|m| m.modified())
                            .unwrap_or(std::time::UNIX_EPOCH),
                        p,
                    )
                })
                .collect();
        found.sort_by(|a, b| b.cmp(a));
        self.album_when = found
            .iter()
            .map(|f| {
                f.0.duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as i64)
            })
            .collect();
        self.album = found.into_iter().map(|f| f.1).collect();
        self.album_img = None;
        self.album_imgs.clear();
    }

    fn menu_items(&self) -> Vec<(&'static str, String)> {
        let fast = self.session.as_ref().is_some_and(|s| s.fast);
        vec![
            ("RESUME", String::new()),
            ("REWIND", String::new()),
            ("SAVE", String::new()),
            ("LOAD", String::new()),
            ("FAST", if fast { "ON" } else { "OFF" }.into()),
            ("START OVER", String::new()),
            (
                "ACHIEVEMENTS",
                match &self.ra_set {
                    Some(set) if !set.achievements.is_empty() => {
                        let (n, _) = set.earned();
                        format!("{n}/{}", set.achievements.len())
                    }
                    _ => String::new(),
                },
            ),
            (
                "CHEATS",
                match self.session.as_ref().map_or(0, |s| s.cheats_on()) {
                    0 => String::new(),
                    n => format!("\u{2605}{n}"),
                },
            ),
            ("OPTIONS", String::new()),
            ("GAMES", String::new()),
        ]
    }

    /// Rows of the list on the screen now.
    fn rows(&self) -> usize {
        match self.mode {
            Mode::Menu => self.menu_items().len(),
            Mode::Options => self.options().len(),
            Mode::Slots(_) => SLOTS,
            Mode::Restart => 2,
            Mode::Cheats => self.cheat_list().map_or(0, |l| l.len()),
            Mode::Achievements => self.ra_set.as_ref().map_or(0, |s| s.achievements.len()),
            Mode::Hello(_) => 3,
            _ => 0,
        }
    }

    /// Do what the player asked.
    fn act(&mut self, act: Act, now_ms: u64) -> Go {
        if self.note.is_some() {
            // A note goes with any button (or touch); the button does nothing else.
            if !matches!(act, Act::Touch(_, _, true)) {
                self.note = None;
                self.dirty = true;
            }
            return Go::Stay;
        }
        let act = match act {
            Act::Touch(x, y, _) if self.mode == Mode::Doodle => {
                self.doodle_at(x, y);
                return Go::Stay;
            }
            Act::Touch(x, y, moving) => {
                let Some(t) = self
                    .targets
                    .iter()
                    .find(|((tx, ty, tw, th), _)| {
                        x >= *tx && x < tx + tw && y >= *ty && y < ty + th
                    })
                    .map(|t| t.1)
                else {
                    return Go::Stay;
                };
                match t {
                    Target::Bar => {
                        if let (Mode::Rewind(was), Some(s)) = (self.mode, self.session.as_ref()) {
                            let n = s.rewind.len().max(1);
                            let (bx, bw) = (60, SW - 120);
                            let i = ((x - bx).clamp(0, bw) as usize * (n - 1) + bw as usize / 2)
                                / bw as usize;
                            if i < was {
                                self.scrub = now_ms;
                            }
                            self.mode = Mode::Rewind(i.min(n - 1));
                            self.dirty = true;
                        }
                        return Go::Stay;
                    }
                    Target::Key(k) => {
                        if moving {
                            return Go::Stay;
                        }
                        self.form.kb.at = k;
                        self.login_act(Act::A);
                        self.dirty = true;
                        return Go::Stay;
                    }
                    Target::Field(f) => {
                        self.form.field = f;
                        self.dirty = true;
                        return Go::Stay;
                    }
                    Target::Sort(sort) => {
                        if !moving {
                            self.set_sort(sort);
                            self.dirty = true;
                        }
                        return Go::Stay;
                    }
                    Target::Jump(pos) => {
                        if !moving {
                            self.jump(pos, now_ms);
                            self.dirty = true;
                        }
                        return Go::Stay;
                    }
                    Target::Tab(i) => {
                        if !moving {
                            self.page = Page::ALL[i.min(Page::ALL.len() - 1)];
                            self.cursor = 0;
                            self.reset_armed = None;
                            self.dirty = true;
                        }
                        return Go::Stay;
                    }
                    Target::Pick(row, k) => {
                        if !moving {
                            self.cursor = row;
                            let name = self.option();
                            self.set_choice(name, k);
                            self.dirty = true;
                        }
                        return Go::Stay;
                    }
                    Target::Shade(step) => {
                        self.set_shade(step);
                        self.save_settings();
                        self.dirty = true;
                        return Go::Stay;
                    }
                    _ if moving => return Go::Stay,
                    Target::Act(a) => a,
                    Target::Row(i) => {
                        self.cursor = i;
                        Act::A
                    }
                }
            }
            a => a,
        };
        let rows = self.rows();
        self.dirty = true;
        if matches!(self.mode, Mode::Shelf | Mode::Info) {
            self.code = if act == CODE[self.code] {
                self.code + 1
            } else {
                (act == CODE[0]) as usize
            };
            if self.code == CODE.len() {
                self.code = 0;
                self.go(Mode::Boot);
                self.boot_ms = now_ms;
                return Go::Stay;
            }
        }
        match self.mode {
            Mode::Album(i) => {
                let n = self.album.len().max(1);
                match act {
                    Act::Left | Act::Prev | Act::Up => self.mode = Mode::Album((i + n - 1) % n),
                    Act::Right | Act::Next | Act::Down => self.mode = Mode::Album((i + 1) % n),
                    // One of them as large as fits, and back to the strip.
                    Act::A | Act::Start => self.album_full = !self.album_full,
                    _ if self.album_full => self.album_full = false,
                    _ => self.go(Mode::Shelf),
                }
                Go::Stay
            }
            Mode::Hello(step) => {
                self.hello_act(step, act);
                Go::Stay
            }
            Mode::Notice => self.notice_act(act),
            Mode::Card => {
                self.go(Mode::Shelf);
                Go::Stay
            }
            Mode::Doodle => {
                self.doodle_act(act);
                Go::Stay
            }
            Mode::Boot => {
                self.after_boot();
                Go::Stay
            }
            // Any button skips the intro.
            Mode::Start => match act {
                Act::Touch(..) => Go::Stay,
                _ => {
                    self.sinking = None;
                    Go::Play
                }
            },
            Mode::Shelf => self.shelf_act(act, now_ms),
            Mode::Cheats => {
                let n = rows.max(1);
                let page = self.cheat_page();
                match act {
                    Act::Up => self.cursor = (self.cursor + n - 1) % n,
                    Act::Down => self.cursor = (self.cursor + 1) % n,
                    Act::Left | Act::Prev => self.cursor = self.cursor.saturating_sub(page),
                    Act::Right | Act::Next => self.cursor = (self.cursor + page).min(n - 1),
                    Act::A | Act::Start => match self.session.as_mut() {
                        Some(s) if rows > 0 => s.toggle_cheat(self.cursor),
                        // Offline: try again.
                        Some(s) if s.cheats == Some(cheats::Found::Offline) => {
                            s.cheats = None;
                            self.cheat_rx = None;
                        }
                        _ => {}
                    },
                    Act::B | Act::Menu | Act::Select => {
                        self.go(Mode::Menu);
                        self.cursor = 7;
                    }
                    _ => {}
                }
                Go::Stay
            }
            Mode::Achievements => {
                let n = rows.max(1);
                let page = self.cheevo_page();
                match act {
                    // Rows of four stickers.
                    Act::Up => self.cursor = self.cursor.saturating_sub(4),
                    Act::Down => self.cursor = (self.cursor + 4).min(n - 1),
                    Act::Left => self.cursor = (self.cursor + n - 1) % n,
                    Act::Right => self.cursor = (self.cursor + 1) % n,
                    Act::Prev => self.cursor = self.cursor.saturating_sub(page),
                    Act::Next => self.cursor = (self.cursor + page).min(n - 1),
                    Act::A | Act::Start => {}
                    Act::B | Act::Menu | Act::Select => {
                        self.go(Mode::Menu);
                        self.cursor = 6;
                    }
                    _ => {}
                }
                Go::Stay
            }
            Mode::Login => {
                self.login_act(act);
                Go::Stay
            }
            Mode::Info => {
                match act {
                    // The box beside it, turned over too (where it is a game).
                    Act::Left | Act::Prev | Act::Right | Act::Next => {
                        self.shelf_act(act, now_ms);
                        self.slide = None;
                        if self.middle().is_none() {
                            self.go(Mode::Shelf);
                        }
                    }
                    Act::A | Act::Start => {
                        self.go(Mode::Shelf);
                        return self.open(now_ms);
                    }
                    _ => self.go(Mode::Shelf),
                }
                Go::Stay
            }
            Mode::Play => Go::Stay,
            Mode::Options => {
                self.pressed = match act {
                    Act::Up => button::UP,
                    Act::Down => button::DOWN,
                    Act::Left => button::LEFT,
                    Act::Right => button::RIGHT,
                    Act::A => button::A,
                    Act::B => button::B,
                    _ => 0,
                };
                match act {
                    Act::Up => {
                        self.cursor = (self.cursor + rows - 1) % rows;
                        self.reset_armed = None;
                    }
                    Act::Down => {
                        self.cursor = (self.cursor + 1) % rows;
                        self.reset_armed = None;
                    }
                    // The pages turn as a booklet's.
                    Act::Prev | Act::Next => self.turn_page(act == Act::Next),
                    Act::Left | Act::Right => self.step_option(act == Act::Right),
                    Act::A | Act::Start => return self.choose_option(),
                    Act::B | Act::Menu | Act::Select => return self.back(),
                    _ => {}
                }
                Go::Stay
            }
            Mode::Menu | Mode::Slots(_) | Mode::Restart => {
                match act {
                    Act::Up | Act::Prev => self.cursor = (self.cursor + rows - 1) % rows,
                    Act::Down | Act::Next => self.cursor = (self.cursor + 1) % rows,
                    // The save files are side by side.
                    Act::Left if matches!(self.mode, Mode::Slots(_)) => {
                        self.cursor = (self.cursor + rows - 1) % rows
                    }
                    Act::Right if matches!(self.mode, Mode::Slots(_)) => {
                        self.cursor = (self.cursor + 1) % rows
                    }
                    // A file locked is not saved over.
                    Act::Select if matches!(self.mode, Mode::Slots(_)) => {
                        if let Some(s) = self.session.as_mut() {
                            s.toggle_lock(self.cursor);
                        }
                    }
                    Act::A | Act::Start => return self.choose(),
                    Act::B | Act::Menu | Act::Select => return self.back(),
                    Act::Rewind if self.mode == Mode::Menu => self.open_rewind(),
                    Act::Fast if self.mode == Mode::Menu => {
                        if let Some(s) = self.session.as_mut() {
                            s.fast = !s.fast;
                        }
                    }
                    _ => {}
                }
                Go::Stay
            }
            Mode::Rewind(i) => {
                let n = self.session.as_ref().map_or(0, |s| s.rewind.len());
                match act {
                    Act::Left | Act::Up | Act::Prev | Act::Rewind => {
                        if i > 0 {
                            self.scrub = now_ms;
                        }
                        self.mode = Mode::Rewind(i.saturating_sub(1));
                    }
                    Act::Right | Act::Down | Act::Next => {
                        self.mode = Mode::Rewind((i + 1).min(n.saturating_sub(1)))
                    }
                    Act::A | Act::Start => {
                        if let Some(s) = self.session.as_mut() {
                            if let Err(why) = s.rewind_to(i) {
                                self.note = Some(why);
                                return Go::Stay;
                            }
                        }
                        return Go::Play;
                    }
                    Act::B | Act::Menu | Act::Select => self.go(Mode::Menu),
                    _ => {}
                }
                Go::Stay
            }
        }
    }

    /// Back one step from a list.
    fn back(&mut self) -> Go {
        match self.mode {
            Mode::Menu => Go::Play,
            Mode::Options if self.session.is_none() => {
                self.go(Mode::Shelf);
                Go::Stay
            }
            Mode::Options => {
                self.go(Mode::Menu);
                self.cursor = 8;
                Go::Stay
            }
            _ => {
                let from = self.mode;
                self.go(Mode::Menu);
                self.cursor = match from {
                    Mode::Slots(true) => 2,
                    Mode::Slots(false) => 3,
                    Mode::Restart => 5,
                    _ => 0,
                };
                Go::Stay
            }
        }
    }

    /// The row under the cursor, chosen.
    fn choose(&mut self) -> Go {
        let at = self.cursor;
        match self.mode {
            Mode::Menu => match at {
                0 => Go::Play,
                1 => {
                    self.open_rewind();
                    Go::Stay
                }
                2 => {
                    self.go(Mode::Slots(true));
                    Go::Stay
                }
                3 => {
                    self.go(Mode::Slots(false));
                    Go::Stay
                }
                4 => {
                    if let Some(s) = self.session.as_mut() {
                        s.fast = !s.fast;
                    }
                    Go::Stay
                }
                5 => {
                    self.go(Mode::Restart);
                    Go::Stay
                }
                6 => {
                    self.go(Mode::Achievements);
                    Go::Stay
                }
                7 => {
                    self.go(Mode::Cheats);
                    Go::Stay
                }
                8 => {
                    self.open_options(Page::Picture, "");
                    Go::Stay
                }
                _ => {
                    self.leave();
                    Go::Stay
                }
            },
            Mode::Slots(save) => {
                let Some(s) = self.session.as_mut() else {
                    return Go::Stay;
                };
                if save && s.meta.locked[at.min(SLOTS - 1)] {
                    self.note = Some(format!("File {} is locked. SELECT unlocks it.", at + 1));
                    Go::Stay
                } else if save {
                    s.save_slot(at, self.unix);
                    self.back();
                    self.note = Some(format!("Saved in file {}.", at + 1));
                    Go::Stay
                } else {
                    match s.load_slot(at) {
                        Ok(()) => Go::Play,
                        Err(why) => {
                            self.note = Some(why);
                            Go::Stay
                        }
                    }
                }
            }
            Mode::Restart => {
                if at == 1 {
                    if let Some(s) = self.session.as_mut() {
                        return match s.restart(self.unix) {
                            Ok(()) => Go::Play,
                            Err(why) => {
                                self.note = Some(why);
                                Go::Stay
                            }
                        };
                    }
                }
                self.back()
            }
            Mode::Options => self.choose_option(),
            _ => Go::Stay,
        }
    }

    /// Something moves on the screen at `now_ms`: it is drawn again until it stops.
    fn moving(&self, now_ms: u64) -> bool {
        match self.mode {
            Mode::Boot | Mode::Start => true,
            Mode::Shelf | Mode::Info => self.slide.is_some_and(|(_, t)| now_ms < t + SLIDE_MS + 1),
            Mode::Rewind(_) => now_ms < self.scrub + SCRUB_MS + 1,
            _ => false,
        }
    }

    /// Ask for the boxes of the games not had yet (once a shelf).
    fn ask_boxes(&mut self, sim: bool) {
        if !self.boxes_asked {
            self.boxes_asked = true;
            let games: Vec<Game> = self
                .games
                .iter()
                .filter(|g| !self.boxes.contains_key(&g.key))
                .cloned()
                .collect();
            self.boxes_rx = Some(art::boxes(games, &self.data, self.settings.art && !sim));
        }
    }

    /// Into the login: the QR code for a phone first, when the reader is on a network.
    pub fn open_login(&mut self) {
        let mut f = LoginForm::default();
        if self.sim {
            f.phone = true;
            f.url = Some("http://192.168.1.23:8765/k7mq2xw9p".into());
        } else if let Some(ip) = phone::local_ip() {
            let log_in: phone::LogIn = Box::new(retro::log_in_now);
            if let Ok(server) = phone::start(ip, log_in) {
                f.phone = true;
                f.url = Some(server.url.clone());
                f.server = Some(server);
            }
        }
        if !f.phone {
            f.status = Some("NOT ON WI-FI: TYPE IT HERE".into());
        }
        self.form = f;
        self.go(Mode::Login);
    }

    /// Logged in (here or from a phone): the token kept, back to the options.
    fn logged_in(&mut self, login: retro::Login) {
        retro::save_login(&self.data, &login);
        self.note = Some(format!("LOGGED IN AS {}", login.user.to_uppercase()));
        self.ra = Some(login);
        self.ra_for = None;
        self.login_rx = None;
        self.form = LoginForm::default();
        self.open_options(Page::Console, "ACHIEVEMENTS");
    }

    /// A button or a key on the login.
    fn login_act(&mut self, act: Act) {
        if self.form.phone {
            match act {
                Act::B | Act::Menu => {
                    self.form = LoginForm::default();
                    self.open_options(Page::Console, "ACHIEVEMENTS");
                }
                // Typing on the reader instead (the phone's page still works).
                Act::A | Act::Start | Act::Select | Act::Char(_) => {
                    self.form.phone = false;
                    if let Act::Char(_) = act {
                        return self.login_act(act);
                    }
                }
                _ => {}
            }
            self.dirty = true;
            return;
        }
        fn field(f: &mut LoginForm) -> &mut String {
            if f.field == 0 {
                &mut f.user
            } else {
                &mut f.pass
            }
        }
        let f = &mut self.form;
        let key = match act {
            Act::Char(c) => Some(keys::Key::Char(c)),
            Act::Del => Some(keys::Key::Del),
            Act::Start => Some(keys::Key::Ok),
            Act::A => f.kb.press(),
            Act::Up => {
                if !f.kb.step(keys::Dir::Up) {
                    f.field = 0;
                }
                None
            }
            Act::Down => {
                f.kb.step(keys::Dir::Down);
                None
            }
            Act::Left => {
                f.kb.step(keys::Dir::Left);
                None
            }
            Act::Right => {
                f.kb.step(keys::Dir::Right);
                None
            }
            Act::Select => {
                f.field = 1 - f.field;
                None
            }
            Act::Fav => {
                f.phone = true;
                None
            }
            Act::B | Act::Menu => {
                self.form = LoginForm::default();
                self.open_options(Page::Console, "ACHIEVEMENTS");
                return;
            }
            _ => None,
        };
        match key {
            Some(keys::Key::Char(c)) => {
                if field(f).chars().count() < 64 {
                    field(f).push(c);
                }
            }
            Some(keys::Key::Del) => {
                field(f).pop();
            }
            Some(keys::Key::Ok) => {
                if f.user.trim().is_empty() {
                    f.field = 0;
                    f.status = Some("YOUR NAME?".into());
                } else if f.pass.is_empty() {
                    f.field = 1;
                    f.status = Some("YOUR PASSWORD?".into());
                } else if self.sim {
                    f.status = Some("OFFLINE".into());
                } else {
                    f.status = Some("LOGGING IN...".into());
                    self.login_rx = Some(retro::log_in(f.user.trim().to_string(), f.pass.clone()));
                }
            }
            None => {}
        }
        self.dirty = true;
    }

    /// RetroAchievements, as the game goes: logged in, the game's achievements asked for,
    /// those earned sent and popped up over the game.
    fn cheevo_tick(&mut self, now_ms: u64) {
        let net = self.settings.art && !self.sim;
        if let Some(rx) = self.login_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(login)) => self.logged_in(login),
                Ok(Err(why)) => {
                    self.form.status = Some(why.to_uppercase());
                    self.login_rx = None;
                    self.dirty = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(_) => self.login_rx = None,
            }
        }
        // Logged in from a phone.
        if let Some(login) = self.form.server.as_ref().and_then(|s| s.rx.try_recv().ok()) {
            self.logged_in(login);
        }
        // A game open: its achievements asked for, once.
        match (self.session.as_ref(), self.ra.as_ref()) {
            (Some(s), Some(login)) if self.ra_for.as_deref() != Some(s.game.key.as_str()) => {
                self.ra_for = Some(s.game.key.clone());
                self.ra_set = None;
                self.ra_note = None;
                self.ra_rx = Some(retro::start(s.game.clone(), &self.data, login.clone(), net));
            }
            (None, _) if self.ra_for.is_some() => {
                self.ra_for = None;
                self.ra_rx = None;
                self.ra_set = None;
                self.popups.clear();
            }
            _ => {}
        }
        if let Some(rx) = self.ra_rx.as_ref() {
            loop {
                match rx.try_recv() {
                    Ok(retro::News::Set(set)) => {
                        if let Some(s) = self.session.as_mut() {
                            s.set_cheevos(
                                set.achievements
                                    .iter()
                                    .filter(|a| !a.earned)
                                    .map(|a| (a.id, a.mem.clone()))
                                    .collect(),
                            );
                        }
                        self.ra_set = Some(set);
                        self.dirty = true;
                    }
                    Ok(retro::News::Badge(name, img)) => {
                        self.badges.insert(name, img);
                        self.dirty |= self.mode == Mode::Achievements;
                    }
                    Ok(retro::News::None) => {
                        if self
                            .ra_set
                            .as_ref()
                            .is_none_or(|s| s.achievements.is_empty())
                        {
                            self.ra_set = Some(retro::Set::default());
                        }
                        self.dirty = true;
                    }
                    Ok(retro::News::Refused(why)) => {
                        self.ra_note = Some(why.to_uppercase());
                        self.dirty = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        self.ra_rx = None;
                        break;
                    }
                }
            }
        }
        // Earned now.
        let earned = self
            .session
            .as_mut()
            .map(|s| s.take_earned())
            .unwrap_or_default();
        if let (Some(set), Some(login)) = (self.ra_set.as_mut(), self.ra.as_ref()) {
            for id in earned {
                let Some(a) = set
                    .achievements
                    .iter_mut()
                    .find(|a| a.id == id && !a.earned)
                else {
                    continue;
                };
                a.earned = true;
                self.popups.push_back(Popup {
                    head: "\u{2605} ACHIEVEMENT! \u{2605}".into(),
                    title: a.title.clone(),
                    foot: format!("+{} POINTS", a.points),
                    badge: self.badges.get(&a.badge).cloned(),
                });
                retro::earn(&self.data, login.clone(), id, set.hash.clone(), net);
                if set.achievements.iter().all(|a| a.earned) {
                    self.popups.push_back(Popup {
                        head: "\u{2605} MASTERED! \u{2605}".into(),
                        title: set.title.clone(),
                        foot: format!(
                            "ALL {} \u{b7} {} POINTS",
                            set.achievements.len(),
                            set.points()
                        ),
                        badge: None,
                    });
                }
                retro::keep_set(&self.data, set);
            }
        }
        // The boxes, one after the other, while the game plays.
        if self.mode == Mode::Play {
            // A round number of hours played, reached now.
            if let Some(s) = self.session.as_ref() {
                let hours = s.played_seconds() / 3600;
                if hours > self.hours {
                    self.hours = hours;
                    if MILESTONES.contains(&hours) && self.settings.milestones {
                        self.popups.push_back(Popup {
                            head: "TIME PLAYED!".into(),
                            title: s.game.name.clone(),
                            foot: if hours == 1 {
                                "1 HOUR".into()
                            } else {
                                format!("{hours} HOURS")
                            },
                            badge: None,
                        });
                    }
                }
            }
            if let Some(s) = self.session.as_mut() {
                let done = s
                    .popup
                    .as_ref()
                    .is_none_or(|(_, t0)| !popup::showing(now_ms.saturating_sub(*t0)));
                if done {
                    s.popup = self.popups.pop_front().map(|p| (p, now_ms));
                }
            }
        }
    }

    /// The cheats of the game open, when known.
    fn cheat_list(&self) -> Option<&[cheats::Cheat]> {
        match self.session.as_ref()?.cheats.as_ref()? {
            cheats::Found::List(l) => Some(l),
            _ => None,
        }
    }

    /// Cheats on a page of the screen.
    fn cheat_page(&self) -> usize {
        ((pad::game_area(self.front_look()).h as i32 - CHEATS_TOP - 90) / CHEAT_ROW).max(1) as usize
    }

    /// Look for the open game's cheats, if not known yet.
    fn ask_cheats(&mut self, sim: bool) {
        let Some(s) = self.session.as_ref() else {
            return;
        };
        if s.cheats.is_some() || self.cheat_rx.is_some() {
            return;
        }
        self.cheat_rx = Some(cheats::fetch(
            s.game.clone(),
            &self.data,
            self.settings.art && !sim,
        ));
    }

    /// The cheats, if they came.
    fn new_cheats(&mut self) {
        let Some(rx) = self.cheat_rx.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(found) => {
                if let Some(s) = self.session.as_mut() {
                    s.set_cheats(found);
                }
                self.cheat_rx = None;
                self.dirty = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.cheat_rx = None,
        }
    }

    /// Look up the game in the middle of the shelf, if it is not known yet.
    fn ask_info(&mut self, sim: bool) {
        let Some(game) = self.games.get(self.at).cloned() else {
            return;
        };
        if self.infos.contains_key(&game.key)
            || self.info_rx.as_ref().is_some_and(|(k, _)| *k == game.key)
        {
            return;
        }
        let rx = meta::fetch(game.clone(), &self.data, self.settings.art && !sim);
        self.info_rx = Some((game.key, rx));
    }

    /// What came of the look-up so far: shown when it is of the game shown.
    fn new_info(&mut self) {
        let Some((key, rx)) = self.info_rx.as_ref() else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok((facts, found)) => {
                    let had = self.infos.entry(key.clone()).or_insert((None, None));
                    if facts.is_some() {
                        had.0 = facts;
                    }
                    if found.is_some() {
                        had.1 = found;
                    }
                    if self.mode == Mode::Info {
                        self.dirty = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    // Kept only when it came to something: an unfinished one is asked again.
                    if self.infos.get(key).is_none_or(|i| i.1.is_none()) {
                        self.infos.remove(key);
                    }
                    self.info_rx = None;
                    return;
                }
            }
        }
    }

    /// Boxes that arrived: the shelf is drawn again if it shows one of them.
    fn new_boxes(&mut self) {
        let Some(rx) = self.boxes_rx.as_ref() else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok((key, art)) => {
                    if let Art::Cover(_) = art {
                        self.boxes.insert(key, art);
                    }
                    if self.mode == Mode::Shelf {
                        self.dirty = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.boxes_rx = None;
                    return;
                }
            }
        }
    }

    /// The power light as it is now.
    fn led(&self, now_ms: u64, last_input_ms: u64) -> Led {
        match self.mode {
            Mode::Boot | Mode::Start => match now_ms.saturating_sub(self.boot_ms) {
                0..=119 => Led::Off,
                120..=239 => Led::Dim,
                _ => Led::On,
            },
            // The battery nearly empty: the light is dim, and goes out a second in two.
            Mode::Shelf | Mode::Play if self.low_battery => {
                if now_ms % 2000 < 1000 {
                    Led::Dim
                } else {
                    Led::Off
                }
            }
            Mode::Shelf | Mode::Play => {
                if now_ms % BEAT_MS < BEAT_DIM_MS {
                    Led::Dim
                } else {
                    Led::On
                }
            }
            _ if now_ms.saturating_sub(last_input_ms) < BLINK_FOR_MS => {
                if (now_ms / BLINK_MS).is_multiple_of(2) {
                    Led::On
                } else {
                    Led::Off
                }
            }
            _ => Led::On,
        }
    }

    /// The game's picture now, while it plays.
    fn shot(&self) -> Vec<u8> {
        match (self.mode, self.session.as_ref()) {
            (Mode::Play, Some(s)) => s.shot(),
            _ => Vec::new(),
        }
    }

    /// What is on the console's screen: the game's picture `shot` while it plays, else
    /// the console's own.
    fn pic<'a>(&self, shot: &'a [u8], l: &'a Lcd) -> Pic<'a> {
        if self.mode == Mode::Play {
            Pic::Game(shot)
        } else {
            Pic::Screen(&l.c.pixels)
        }
    }

    /// Which front the console has: the game's while one is open, else its own.
    fn front_id(&self) -> Option<(String, bool, pad::Look)> {
        let look = self.front_look();
        if self.sinking.is_some() {
            // The box is still going down into the shelf.
            return None;
        }
        match (self.mode, self.session.as_ref()) {
            // A colour game's intro is on the console's own front, of the colour kind.
            (Mode::Start, Some(s)) if s.game.color => Some(("#colour console".into(), false, look)),
            (Mode::Start, Some(s)) if s.game.advance => {
                Some(("#advance console".into(), false, look))
            }
            (Mode::Boot | Mode::Start | Mode::Shelf, _) | (_, None) => None,
            (_, Some(s)) => Some((s.game.key.clone(), false, look)),
        }
    }

    /// The kind of front the console has now: the game's while one is open (an
    /// Advance's for its intro and menus too), the Game Boy's on the shelf.
    pub fn front_look(&self) -> pad::Look {
        let Some(s) = self.session.as_ref().filter(|_| self.sinking.is_none()) else {
            return pad::Look::GameBoy;
        };
        match (self.mode, s.game.look()) {
            (Mode::Start, _) if s.game.color => pad::Look::Color,
            (Mode::Start, pad::Look::Advance) => pad::Look::Advance,
            (Mode::Boot | Mode::Start | Mode::Shelf, _) => pad::Look::GameBoy,
            (_, look) => look,
        }
    }

    fn draw_front(&self, c: &mut Canvas) {
        match (self.front_id(), self.session.as_ref()) {
            (Some(_), Some(_)) if self.mode == Mode::Start => {
                pad::draw_frame(c, self.front_look(), false, self.turbo())
            }
            (Some(_), Some(s)) => pad::draw_frame(c, self.front_look(), s.fast, self.turbo()),
            _ => pad::draw_frame(c, pad::Look::GameBoy, false, self.turbo()),
        }
    }

    /// Draw the screen as it is at `now_ms`.
    pub fn draw(&mut self, l: &mut Lcd, now_ms: u64) {
        self.targets.clear();
        // The screen is as large as the console's: an Advance's is shorter.
        l.h = pad::game_area(self.front_look()).h as i32;
        if self.poster {
            self.draw_poster(l);
            return;
        }
        match self.mode {
            Mode::Boot | Mode::Start => self.draw_boot(l, now_ms),
            Mode::Shelf => self.draw_shelf(l, now_ms),
            Mode::Play => {
                if let Some(s) = self.session.as_ref() {
                    l.game(&s.shot(), 0, 0, SW, l.h);
                }
            }
            Mode::Menu => {
                self.behind(l);
                let title = self
                    .session
                    .as_ref()
                    .map_or(String::new(), |s| s.game.name.clone());
                let items = self.menu_items();
                self.list(l, &title, &items);
            }
            Mode::Options => {
                if self.tries_picture() {
                    // The picture as it is, the options under it: what they do is seen
                    // as they are changed.
                    l.game(&self.paused, 0, 0, SW, l.h);
                } else if self.session.is_some() {
                    self.behind(l);
                } else {
                    self.draw_shelf(l, now_ms);
                    l.fade();
                    self.targets.clear();
                }
                self.draw_options(l);
            }
            Mode::Restart => {
                self.behind(l);
                self.list(
                    l,
                    "START OVER?",
                    &[("NO", String::new()), ("YES", String::new())],
                );
            }
            Mode::Slots(save) => self.draw_slots(l, save),
            Mode::Rewind(i) => self.draw_rewind(l, i, now_ms),
            Mode::Info => self.draw_info(l, now_ms),
            Mode::Cheats => self.draw_cheats(l),
            Mode::Achievements => self.draw_cheevos(l),
            Mode::Login => self.draw_login(l),
            Mode::Album(i) if self.album_full => self.draw_album(l, i),
            Mode::Album(i) => self.draw_strip(l, i),
            Mode::Hello(step) => self.draw_hello(l, step),
            Mode::Notice => self.draw_notice(l),
            Mode::Card => self.draw_card(l),
            Mode::Doodle => self.draw_doodle(l),
        }
        if let Some(note) = self.note.clone() {
            let lines = lcd::wrap(&note, 22, 5);
            let h = 80 + lines.len() as i32 * 44;
            let y = (l.h - h) / 2;
            l.window(60, y, SW - 120, h);
            for (i, line) in lines.iter().enumerate() {
                l.text_mid(line, 60, SW - 120, y + 42 + i as i32 * 44, 4, true);
            }
            self.targets.clear();
        }
    }

    /// The paused game, lighter, behind a menu.
    fn behind(&self, l: &mut Lcd) {
        l.game(&self.paused, 0, 0, SW, l.h);
        l.fade();
    }

    /// The intro, in steps of [`INTRO_STEP_MS`]: the console's name, in its own leaning
    /// letters, drops in and bounces, a shine runs across it and sparkles pop round it; a
    /// colour game's "COLOR" follows, its round letters dropping in one by one.
    fn draw_boot(&mut self, l: &mut Lcd, now_ms: u64) {
        if let Some(t) = self.sinking {
            if now_ms < t + SLIDE_MS {
                // The game's box going down into the shelf, before its intro.
                self.draw_shelf(l, now_ms);
                self.targets.clear();
                return;
            }
            self.sinking = None;
        }
        l.clear();
        let step = (now_ms.saturating_sub(self.boot_ms) / INTRO_STEP_MS) as i32;
        if step < 1 {
            return;
        }
        let color = self.mode == Mode::Start && self.session.as_ref().is_some_and(|s| s.game.color);
        if self.mode == Mode::Start && self.session.as_ref().is_some_and(|s| s.game.advance) {
            Self::draw_advance_intro(l, step);
            return;
        }
        let name = "INKBOY";
        let size = 16;
        let (w, h) = (Lcd::slanted_width(name, size), 7 * size);
        let x = (SW - w) / 2;
        let rest = if color { 196 } else { (l.h - h) / 2 - 20 };
        // Down, past where it rests, back up a little, and still.
        let fall = [-h - 20, rest - 180, rest - 40, rest + 26, rest - 10, rest];
        let y = fall[((step - 1) as usize).min(fall.len() - 1)];
        l.slanted(name, x, y, size);
        let landed = step as usize >= fall.len();
        let after = step - fall.len() as i32;
        // The shine, across in four steps.
        if landed && after < 4 {
            l.shine(x, y, w, h, -60 + after * (w + 60) / 3, 26);
        }
        // Sparkles round the name, popping and gone.
        if landed {
            let mut spots = vec![
                (x - 30, y + 10, 0),
                (x + w + 20, y + 30, 1),
                (x + w - 60, y - 34, 2),
                (x + 40, y + h + 26, 3),
            ];
            if self.rare && self.mode == Mode::Boot {
                // Once in a while it sparkles all over.
                spots.extend([
                    (x + 120, y - 70, 1),
                    (x - 60, y + h + 10, 2),
                    (x + w + 40, y + h + 40, 0),
                    (x + w / 2, y + h + 70, 3),
                    (x + w / 2 - 90, y - 90, 4),
                    (x + w + 50, y - 60, 5),
                    (x - 50, y - 50, 6),
                ]);
            }
            for (sx, sy, k) in spots {
                let age = after - k;
                let r = match age {
                    0 => 14,
                    1 => 30,
                    2 => 18,
                    _ => 0,
                };
                l.sparkle(sx, sy, r);
            }
        }
        // A colour game: "COLOR" in round letters, dropping in one by one and bouncing.
        if color && landed {
            let (bsize, puff) = (17, 8);
            let letters = ["C", "O", "L", "O", "R"];
            let total: i32 = letters
                .iter()
                .map(|c| Lcd::bubble_width(c, bsize, puff) - 4)
                .sum();
            let mut lx = (SW - total) / 2;
            let top = rest + h + 56;
            for (i, c) in letters.iter().enumerate() {
                let age = after - i as i32;
                if age >= 0 {
                    let bounce = [-50, 12, 0][(age as usize).min(2)];
                    let sit = [6, -6, 6, -6, 6][i];
                    l.bubble(c, lx, top + sit + bounce, bsize, puff, i % 2 == 1);
                }
                lx += Lcd::bubble_width(c, bsize, puff) - 4;
            }
        }
    }

    /// An Advance game's intro, at its `step` (from 1), as the Advance's own: a ball of
    /// light runs along the line of the name, which is there behind it; it bursts at the
    /// end in a ring, a shine runs back across the name, and "ADVANCE" comes in under it
    /// letter by letter, then a sparkle.
    fn draw_advance_intro(l: &mut Lcd, step: i32) {
        let name = "INKBOY";
        let size = 14;
        let (w, h) = (Lcd::slanted_width(name, size), 7 * size);
        let x = (SW - w) / 2;
        let y = (l.h - h) / 2 - 50;
        let mid = y + h / 2;
        const RUN: i32 = 6;
        // The light's way: from off the left to past the name's end.
        let (from, to) = (x - 80, x + w + 40);
        if step <= RUN {
            let bx = from + (to - from) * step / RUN;
            l.slanted(name, x, y, size);
            // Nothing yet ahead of the light.
            l.rect(bx, y - 10, SW - bx, h + 20, false);
            // The light: a white ball in a black ring, with a trail of dots behind it.
            pixel::disc(&mut l.c, bx, mid, 34, 2, INK);
            pixel::disc(&mut l.c, bx, mid, 26, 2, PAPER);
            l.sparkle(bx, mid, 18);
            for k in 1..4 {
                let tx = bx - k * 46;
                if tx > from {
                    pixel::disc(&mut l.c, tx, mid, 10 - 2 * k, 2, INK);
                }
            }
            return;
        }
        let after = step - RUN;
        l.slanted(name, x, y, size);
        // The burst: a ring growing round where the light stopped, then gone.
        let ring = [40, 80, 120];
        if let Some(r) = ring.get((after - 1) as usize) {
            let (cx, cy) = (to, mid);
            pixel::disc(&mut l.c, cx, cy, *r, 2, INK);
            pixel::disc(&mut l.c, cx, cy, r - 6, 2, PAPER);
            l.slanted(name, x, y, size);
            l.sparkle(cx, cy, r / 2);
        }
        // The shine, back across the name.
        if (2..6).contains(&after) {
            let at = w - (after - 2) * (w + 60) / 3;
            l.shine(x, y, w, h, at, 26);
        }
        // "ADVANCE" under it, a letter a step, each coming up from below.
        let word = "ADVANCE";
        let asize = 6;
        let aw = pixel::width_of(word, asize, true);
        let ax = (SW - aw) / 2;
        let ay = y + h + 60;
        let shown = (after - 3).clamp(0, word.len() as i32);
        let adv = pixel::width_of("AA", asize, true) - pixel::width_of("A", asize, true);
        for (i, ch) in word.chars().enumerate().take(shown as usize) {
            let age = after - 3 - i as i32;
            let lift = [24, 8, 0][(age as usize).min(2)];
            pixel::text_of(
                &mut l.c,
                &ch.to_string(),
                ax + i as i32 * adv,
                ay + lift,
                asize,
                INK,
                true,
            );
        }
        if shown == word.len() as i32 {
            let age = after - 3 - word.len() as i32;
            let r = [16, 28, 14].get(age as usize).copied().unwrap_or(0);
            l.sparkle(ax + aw + 26, ay - 10, r);
            // A line under it all, drawn out from the middle.
            let half = (aw / 2) * (age + 1).min(3) / 3;
            l.rect(SW / 2 - half, ay + 7 * asize + 20, 2 * half, 4, true);
        }
    }

    /// Typing a login: the name and the password (as stars), over a grid of letters.
    fn draw_login(&mut self, l: &mut Lcd) {
        if self.session.is_some() {
            self.behind(l);
        } else {
            let now = self.boot_ms;
            self.draw_shelf(l, now);
            l.fade();
            self.targets.clear();
        }
        let (x, w) = (16, SW - 32);
        l.window(x, 8, w, l.h - 16);
        l.text_mid("RETROACHIEVEMENTS", x, w, 26, 4, true);
        if self.form.phone {
            return self.draw_qr(l, x, w);
        }
        if self.form.url.is_some() {
            // Back to the QR code.
            let (bw, bx) = (lcd::width("QR", 3) + 24, x + w - lcd::width("QR", 3) - 40);
            l.rect(bx, 20, bw, 40, true);
            l.text_mid("QR", bx, bw, 30, 3, false);
            self.targets
                .push(((bx - 10, 10, bw + 20, 60), Target::Act(Act::Fav)));
        }
        let f = &self.form;
        let fields = [
            ("NAME", f.user.clone()),
            ("PASSWORD", "*".repeat(f.pass.chars().count())),
        ];
        let bx = x + 30 + lcd::width("PASSWORD", 3) + 20;
        for (i, (name, value)) in fields.iter().enumerate() {
            let fy = 76 + i as i32 * 58;
            l.text(name, x + 30, fy + 14, 3, true);
            let bw = x + w - 30 - bx;
            let t = if i == f.field { 4 } else { 2 };
            l.rect(bx, fy, bw, 48, true);
            l.rect(bx + t, fy + t, bw - 2 * t, 48 - 2 * t, false);
            let room = ((bw - 30) / (lcd::width("MM", 3) - lcd::width("M", 3))).max(4) as usize;
            let shown: String = {
                let n = value.chars().count();
                value.chars().skip(n.saturating_sub(room)).collect()
            };
            l.text(&shown, bx + 14, fy + 14, 3, true);
            if i == f.field {
                // The cursor: a block after the letters.
                l.rect(bx + 14 + lcd::width(&shown, 3) + 4, fy + 10, 14, 28, true);
            }
            self.targets.push(((bx, fy, bw, 48), Target::Field(i)));
        }
        if let Some(st) = &f.status {
            l.text_mid(&lcd::cut(st, 32), x, w, 76 + 2 * 58 + 6, 3, true);
        }
        // The keyboard, at the bottom of the screen.
        let room = 76 + 2 * 58 + 40;
        for (r, k) in f.kb.clone().draw(l, x, w, l.h - 18, room) {
            self.targets.push((r, Target::Key(k)));
        }
    }

    /// The QR code of the login page for a phone, and a key to type here instead.
    fn draw_qr(&mut self, l: &mut Lcd, x: i32, w: i32) {
        let url = self.form.url.clone().unwrap_or_default();
        let lines = ["SCAN WITH A PHONE", "ON THE SAME WI-FI"];
        let button_h = 56;
        let text_h = 2 * 36 + 30;
        let top = 76;
        let avail = l.h - 16 - top - text_h - button_h - 30;
        if let Some((dots, n)) = phone::qr(&url) {
            let side = n as i32 + 8;
            let cell = (avail.min(w - 80) / side).max(2);
            let size = side * cell;
            let (qx, qy) = (x + (w - size) / 2, top);
            l.rect(qx - 3, qy - 3, size + 6, size + 6, true);
            l.rect(qx, qy, size, size, false);
            for (i, dark) in dots.iter().enumerate() {
                if *dark {
                    let (cx, cy) = ((i % n) as i32 + 4, (i / n) as i32 + 4);
                    l.rect(qx + cx * cell, qy + cy * cell, cell, cell, true);
                }
            }
            let mut ty = qy + size + 16;
            for t in lines {
                l.text_mid(t, x, w, ty, 4, true);
                ty += 36;
            }
            let shown = url.trim_start_matches("http://");
            l.text_mid(&lcd::cut(shown, 50), x, w, ty + 2, 2, true);
        }
        let label = "TYPE IT HERE INSTEAD";
        let bw = lcd::width(label, 3) + 48;
        let (bx, by) = (x + (w - bw) / 2, l.h - 16 - button_h - 10);
        l.rect(bx, by, bw, button_h, true);
        l.text_mid(label, bx, bw, by + (button_h - 21) / 2, 3, false);
        self.targets.push((
            (bx - 10, by - 10, bw + 20, button_h + 20),
            Target::Act(Act::A),
        ));
    }

    /// The game's cheats: a page of them, each with a box ticked with a star when it is on.
    fn draw_cheats(&mut self, l: &mut Lcd) {
        self.behind(l);
        let (x, w) = (16, SW - 32);
        l.window(x, 8, w, l.h - 16);
        let on = self.session.as_ref().map_or(0, |s| s.cheats_on());
        let title = if on > 0 {
            format!("\u{2605} CHEATS \u{b7} {on} ON \u{2605}")
        } else {
            "\u{2605} CHEATS \u{2605}".into()
        };
        l.text_mid(&title, x, w, 34, 4, true);
        l.rect(x + 24, 80, w - 48, 3, true);
        let status = match self.session.as_ref().and_then(|s| s.cheats.as_ref()) {
            None => Some("LOOKING FOR CHEATS..."),
            Some(cheats::Found::Offline) => Some("OFFLINE"),
            Some(cheats::Found::None) => Some("NO CHEATS FOR THIS GAME"),
            Some(cheats::Found::List(_)) => None,
        };
        if let Some(st) = status {
            l.text_mid(st, x, w, (l.h - 30) / 2, 4, true);
            self.targets.push(((0, 0, SW, SH), Target::Act(Act::A)));
            return;
        }
        let list: Vec<(String, bool)> = {
            let s = self.session.as_ref().expect("a game");
            self.cheat_list()
                .unwrap_or(&[])
                .iter()
                .map(|c| (c.name.clone(), s.cheats_on.contains(&c.name)))
                .collect()
        };
        let page = self.cheat_page();
        let first = self.cursor / page * page;
        let size = 3;
        let tx = x + 92;
        let chars =
            ((x + w - 30 - tx) / (lcd::width("MM", size) - lcd::width("M", size))).max(8) as usize;
        for (k, (name, is_on)) in list.iter().enumerate().skip(first).take(page) {
            let ry = CHEATS_TOP + (k - first) as i32 * CHEAT_ROW;
            let chosen = k == self.cursor;
            if chosen {
                l.rect(x + 14, ry, w - 28, CHEAT_ROW - 6, true);
            }
            // The box: a star in it when on.
            let (bx, by, bs) = (x + 36, ry + (CHEAT_ROW - 6 - 36) / 2, 36);
            l.rect(bx, by, bs, bs, !chosen);
            l.rect(bx + 4, by + 4, bs - 8, bs - 8, chosen);
            if *is_on {
                l.text_mid("\u{2605}", bx, bs, by + 7, 3, !chosen);
            }
            let lines = lcd::wrap(name, chars, 2);
            let th = lines.len() as i32 * 30 - 9;
            let mut ty = ry + (CHEAT_ROW - 6 - th) / 2;
            for line in &lines {
                l.text(line, tx, ty, size, !chosen);
                ty += 30;
            }
            self.targets
                .push(((x + 10, ry, w - 20, CHEAT_ROW), Target::Row(k)));
        }
        let pages = list.len().div_ceil(page);
        if pages > 1 {
            let label = format!("\u{25c0}  {}/{pages}  \u{25b6}", first / page + 1);
            l.text_mid(&label, x, w, l.h - 62, 4, true);
            self.targets
                .push(((0, l.h - 90, 260, 90), Target::Act(Act::Left)));
            self.targets
                .push(((SW - 260, l.h - 90, 260, 90), Target::Act(Act::Right)));
        }
    }

    /// A list in a box in the middle: a title, and rows of a name and a value, the chosen
    /// one in reverse.
    fn list(&mut self, l: &mut Lcd, title: &str, items: &[(&str, String)]) {
        // Rows as tall as fit, at most 58 dots.
        let n = items.len().max(1) as i32;
        let (x, w) = (70, SW - 140);
        let row = ((l.h - 126) / n).min(58);
        let h = 110 + n * row;
        let y = (l.h - h) / 2;
        l.window(x, y, w, h);
        l.text_mid(&lcd::cut(title, 22), x, w, y + 30, 4, true);
        l.rect(x + 24, y + 76, w - 48, 3, true);
        for (i, (name, value)) in items.iter().enumerate() {
            let ry = y + 90 + i as i32 * row;
            let chosen = i == self.cursor;
            if chosen {
                l.rect(x + 20, ry, w - 40, row - 4, true);
            }
            let ty = ry + (row - 30) / 2;
            l.text(name, x + 44, ty, 4, !chosen);
            if !value.is_empty() {
                l.text(value, x + w - 44 - lcd::width(value, 4), ty, 4, !chosen);
            }
            self.targets
                .push(((x + 10, ry, w - 20, row), Target::Row(i)));
        }
    }

    /// A screenshot, as large as fits, its name and which one it is under it. A touch on
    /// the left or right of it turns to the one before or after, in the middle goes back.
    fn draw_album(&mut self, l: &mut Lcd, i: usize) {
        l.rect(0, 0, SW, l.h, true);
        if self.album_img.as_ref().is_none_or(|(at, _)| *at != i) {
            let img = self
                .album
                .get(i)
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|b| crate::art::grey_png(&b));
            self.album_img = img.map(|img| (i, img));
        }
        let (room_w, room_h) = (SW - 40, l.h - 120);
        match self.album_img.as_ref() {
            Some((_, img)) => {
                let (w, h) = fit(img, room_w, room_h);
                let (x, y) = ((SW - w) / 2, 20 + (room_h - h) / 2);
                l.image(img, x, y, w, h);
                l.frame(x - 6, y - 6, w + 12, h + 12, 4);
            }
            None => l.text_mid("THIS ONE CANNOT BE SHOWN", 0, SW, 20 + room_h / 2, 3, false),
        }
        let name = self
            .album
            .get(i)
            .and_then(|p| p.file_stem())
            .map(|n| n.to_string_lossy().to_uppercase());
        let count = format!("{}/{}", i + 1, self.album.len());
        let room = ((SW - 80 - lcd::width(&count, 3)) / 21 - 1).max(4) as usize;
        l.text(
            &lcd::cut(&name.unwrap_or_default(), room),
            40,
            l.h - 62,
            3,
            false,
        );
        l.text(&count, SW - 40 - lcd::width(&count, 3), l.h - 62, 3, false);
        self.targets
            .push(((0, 0, SW / 3, l.h), Target::Act(Act::Left)));
        self.targets
            .push(((SW / 3, 0, SW / 3, l.h), Target::Act(Act::B)));
        self.targets
            .push(((SW - SW / 3, 0, SW / 3, l.h), Target::Act(Act::Right)));
    }
}

/// The size `img` is drawn at to fit `w` by `h`.
fn fit(img: &GreyImage, w: i32, h: i32) -> (i32, i32) {
    let s = (w as f32 / img.width.max(1) as f32).min(h as f32 / img.height.max(1) as f32);
    (
        ((img.width as f32 * s) as i32).clamp(1, w.max(1)),
        ((img.height as f32 * s) as i32).clamp(1, h.max(1)),
    )
}

/// Game buttons as acts.
fn acts_of(bits: u16, out: &mut Vec<Act>) {
    for (bit, act) in [
        (button::UP, Act::Up),
        (button::DOWN, Act::Down),
        (button::LEFT, Act::Left),
        (button::RIGHT, Act::Right),
        (button::A, Act::A),
        (button::B, Act::B),
        (button::START, Act::Start),
        (button::SELECT, Act::Select),
    ] {
        if bits & bit != 0 {
            out.push(act);
        }
    }
}

/// Run the console until it is switched off. The game open is kept on the way out.
pub fn run(con: &mut Console, cx: &mut Ctx) -> End {
    let sim = cx.platform_mut().name == "sim";
    con.sim = sim;
    let (sw, sh) = cx.size();
    let unix0 = cx.platform_mut().clock.unix();
    let offset = cx.platform_mut().clock.utc_offset();
    crate::machine::UTC_OFFSET.store(offset, std::sync::atomic::Ordering::Relaxed);
    con.utc_offset = offset as i64;
    con.load_doodle();
    if !sim {
        // The day the console was first started, and that day each year after; and one
        // start in twenty sparkles more.
        let today = extras::civil(unix0 + con.utc_offset);
        if con.settings.since == 0 {
            con.settings.since = unix0;
            con.save_settings();
        } else {
            let first = extras::civil(con.settings.since + con.utc_offset);
            if today.0 > first.0 && (today.1, today.2) == (first.1, first.2) {
                con.rare = true;
                let years = today.0 - first.0;
                con.note = Some(format!(
                    "Happy birthday, Inkboy! {} year{} of play.",
                    years,
                    if years == 1 { "" } else { "s" }
                ));
            }
        }
        con.rare |= unix0.rem_euclid(20) == 0;
    }
    // The reader's battery, looked at once a minute; and since when the game has run
    // slowly (us).
    let mut battery_at: Option<u64> = None;
    let mut slow_since: Option<u64> = None;
    let started = Instant::now();
    let mut sim_us: Option<u64> = None;
    let mut sim_base = 0;
    let clock = |sim_us: Option<u64>, sim_base: u64| -> u64 {
        if sim {
            sim_us.map_or(0, |t| t - sim_base)
        } else {
            started.elapsed().as_micros() as u64
        }
    };
    // The panel in its mode for games. Which parts of the picture go out when is the
    // console's own (`play::Sender`, a Tusche presenter); the screen mode only keeps the panel in game mode.
    let opts = Options {
        still_ms: u64::MAX,
        ..Options::default()
    };
    let quick = if cx.platform_mut().display.caps().fast {
        Waveform::Fast
    } else {
        Waveform::A2
    };
    let screen = GameScreen::open(cx, pad::PICTURE, (TILE as i32 * pad::SCALE) as u32, opts);
    let mut show = Show::new(Canvas::new(sw, sh), screen, quick);
    let mut lcd = Lcd::default();
    con.unix = unix0;
    con.boot_ms = 0;
    con.ask_boxes(sim);
    if let Some(s) = con.session.as_mut() {
        if con.mode != Mode::Play {
            con.paused = s.shot();
        }
    }
    let mut led = con.led(0, 0);
    con.draw(&mut lcd, 0);
    con.dirty = false;
    let mut front = con.front_id();
    let shot = con.shot();
    // (The runtime cleared the screen with a flash as the app opened: not a second one.)
    show.game_area = pad::game_area(con.front_look());
    show.everything(
        cx,
        con.pic(&shot, &lcd),
        |c| {
            con.draw_front(c);
            pad::draw_led(c, led, con.front_look());
        },
        false,
    );
    if con.mode == Mode::Boot && !sim {
        // The panel is still busy with the flash the app opened with: an intro begun now
        // would queue behind it and come out in jerks. It begins when the panel is done.
        let _ = cx
            .platform_mut()
            .display
            .wait_idle(Duration::from_millis(1200));
        con.boot_ms = clock(sim_us, sim_base) / 1000;
    }
    let mut menu_down = false;
    let mut shot_down = false;
    let mut rew_down = false;

    let mut pace = Pace {
        clock_s: u64::MAX,
        ..Pace::default()
    };
    let mut last_input = 0u64;
    let mut last_keep = 0u64;
    let mut last_battery = 0u64;
    let mut play_from = 0u64;
    // A direction held, and when it next repeats (ms); when tapped buttons come up (ms).
    let mut repeat = (0u16, 0u64);
    let mut tap_until = 0u64;
    // The finger that went down on the screen.
    let mut screen_finger: Option<u32> = None;
    // The finger holding fast forward down (when it is on only while held), and what
    // fast forward is to be: on or off.
    let mut fast_finger: Option<u32> = None;
    // The finger holding the rewind key down (when held it goes back, and plays on when
    // let go), and when it next steps back (ms).
    let mut rew_finger: Option<u32> = None;
    let mut rew_next = 0u64;
    let mut last_clean = 0u64;

    let end = loop {
        let now = clock(sim_us, sim_base);
        let now_ms = now / 1000;
        let wait_ms = if con.mode == Mode::Play {
            pace.next.saturating_sub(now).min(FRAME_US) / 1000
        } else if con.moving(now_ms) || !show.at_rest() {
            20
        } else {
            let mut w = 1000u64;
            if repeat.0 != 0 {
                w = w.min(repeat.1.saturating_sub(now_ms));
            }
            if tap_until > now_ms {
                w = w.min(tap_until - now_ms);
            }
            if rew_finger.is_some() {
                w = w.min(rew_next.saturating_sub(now_ms));
            }
            if !matches!(con.mode, Mode::Shelf | Mode::Play) {
                w = w.min(BLINK_MS - now_ms % BLINK_MS);
            } else {
                // The beat of the light.
                let into = now_ms % BEAT_MS;
                w = w.min(if into < BEAT_DIM_MS {
                    BEAT_DIM_MS - into
                } else {
                    BEAT_MS - into
                });
            }
            if con.boxes_rx.is_some()
                || con.info_rx.is_some()
                || con.cheat_rx.is_some()
                || con.ra_rx.is_some()
                || con.login_rx.is_some()
                || !con.popups.is_empty()
            {
                w = w.min(200);
            }
            w
        };
        let events = cx
            .platform_mut()
            .input
            .poll(Some(Duration::from_millis(wait_ms.max(1))))
            .unwrap_or_default();
        if sim && events.is_empty() {
            break End::ScriptEnd;
        }
        let mut acts: Vec<Act> = Vec::new();
        let mut exit = false;
        let mut sleep = false;
        let mut pause = false;
        let mut rewind = false;
        let mut fast = false;
        let mut fast_to: Option<bool> = None;
        let mut rew_let_go = false;
        for ev in events {
            if sim {
                let t = ev.time_ms() * 1000;
                if sim_us.is_none() {
                    sim_base = t;
                }
                sim_us = Some(t.max(sim_us.unwrap_or(0)));
                // The script's time jumps from event to event: the game runs through the
                // time up to this one with the buttons as they were.
                if con.mode == Mode::Play {
                    let s = con.session.as_mut().expect("a game is open");
                    pace.frames(
                        s,
                        &mut show,
                        cx,
                        &con.settings,
                        clock(sim_us, sim_base),
                        sim,
                        unix0,
                    );
                }
            }
            let playing = con.mode == Mode::Play;
            let ui = |b: u16, acts: &mut Vec<Act>| {
                if !playing {
                    acts_of(b, acts);
                }
            };
            match ev {
                // A wait in a sim script: only time passes.
                Event::Touch { id: u32::MAX, .. } => continue,
                Event::Touch {
                    id,
                    phase: TouchPhase::Down,
                    x,
                    y,
                    ..
                } => match pad::hit(x, y, con.front_look()) {
                    Hit::Screen(sx, sy) => {
                        if playing {
                            pause = true;
                        } else {
                            screen_finger = Some(id);
                            acts.push(Act::Touch(sx, sy, false));
                        }
                    }
                    Hit::Menu => {
                        if playing || pad::on_menu_key(x, y, con.front_look()) {
                            if pad::on_menu_key(x, y, con.front_look()) {
                                // MENU goes down before what it does.
                                let r = pad::draw_menu(&mut show.canvas, true, con.front_look());
                                show.present(cx, r, KEYS, false);
                                tap_until = now_ms + TAP_MS;
                                menu_down = true;
                            }
                            if playing {
                                pause = true;
                            } else {
                                acts.push(Act::Menu);
                            }
                        }
                    }
                    Hit::Shot => {
                        let r = pad::draw_shot(&mut show.canvas, true, con.front_look());
                        show.present(cx, r, KEYS, false);
                        tap_until = now_ms + TAP_MS;
                        shot_down = true;
                        if let Some(s) = con.session.as_mut() {
                            match s.screenshot(&con.books) {
                                Ok(_) => s.flash = Some(now_ms),
                                Err(why) => {
                                    if !playing {
                                        con.note = Some(why);
                                        con.dirty = true;
                                    }
                                }
                            }
                        }
                    }
                    Hit::Fast => {
                        if playing && con.settings.fast_hold {
                            fast_finger = Some(id);
                            fast_to = Some(true);
                        } else if playing {
                            fast = true;
                        } else {
                            acts.push(Act::Fast);
                        }
                    }
                    Hit::Turbo(a) => {
                        // A toggle: it stays down while on.
                        let on = if a {
                            &mut con.settings.turbo_a
                        } else {
                            &mut con.settings.turbo_b
                        };
                        *on = !*on;
                        let on = *on;
                        con.save_settings();
                        let r = pad::draw_turbo(&mut show.canvas, a, on, con.front_look());
                        show.present(cx, r, KEYS, false);
                    }
                    Hit::Rewind => {
                        // The key goes down before what it does.
                        let r = pad::draw_rewind_key(&mut show.canvas, true, con.front_look());
                        show.present(cx, r, KEYS, false);
                        tap_until = now_ms + TAP_MS;
                        rew_down = true;
                        if playing && con.settings.rewind_hold {
                            rew_finger = Some(id);
                            rew_next = now_ms + REWIND_HOLD_AFTER_MS;
                        }
                        if playing {
                            pause = true;
                            rewind = true;
                        } else {
                            acts.push(Act::Rewind);
                        }
                    }
                    Hit::Buttons(b) => {
                        pace.touches.retain(|t| t.0 != id);
                        pace.touches.push((id, b));
                        pace.press(b);
                        tap_until = now_ms + TAP_MS;
                        ui(b, &mut acts);
                    }
                },
                Event::Touch {
                    id,
                    phase: TouchPhase::Move,
                    x,
                    y,
                    ..
                } => {
                    if screen_finger == Some(id) {
                        if let Hit::Screen(sx, sy) = pad::hit(x, y, con.front_look()) {
                            acts.push(Act::Touch(sx, sy, true));
                        }
                    }
                    // A finger sliding from one button to another, as a thumb does on a pad.
                    if let (Some(t), Hit::Buttons(b)) = (
                        pace.touches.iter_mut().find(|t| t.0 == id),
                        pad::hit(x, y, con.front_look()),
                    ) {
                        let new = b & !t.1;
                        t.1 = b;
                        pace.press(new);
                        ui(new, &mut acts);
                    }
                }
                Event::Touch {
                    id,
                    phase: TouchPhase::Up,
                    ..
                } => {
                    pace.touches.retain(|t| t.0 != id);
                    if screen_finger == Some(id) {
                        screen_finger = None;
                    }
                    if fast_finger == Some(id) {
                        fast_finger = None;
                        fast_to = Some(false);
                    }
                    if rew_finger == Some(id) {
                        rew_finger = None;
                        rew_let_go = true;
                    }
                }
                Event::Key { key, down, .. } => match key {
                    Key::PageForward | Key::PageBack | Key::Enter if playing => {
                        let bit = match key {
                            Key::PageBack => button::B,
                            Key::Enter => button::START,
                            _ => button::A,
                        };
                        if !con.settings.page_keys && key != Key::Enter {
                        } else if down {
                            pace.keys |= bit;
                            pace.press(bit);
                        } else {
                            pace.keys &= !bit;
                        }
                    }
                    Key::PageForward if down => acts.push(Act::Next),
                    Key::PageBack if down => acts.push(Act::Prev),
                    Key::Enter if down => acts.push(Act::A),
                    Key::Menu | Key::Back if down && playing => pause = true,
                    Key::Menu if down => acts.push(Act::Menu),
                    Key::Back if down => acts.push(Act::B),
                    Key::Home if down => exit = true,
                    Key::Power if down => sleep = true,
                    _ => continue,
                },
                // Typing the login: letters, rubbing out, Enter.
                Event::Typed {
                    code,
                    down: true,
                    ch,
                    ..
                } if con.mode == Mode::Login && (ch.is_some() || matches!(code, 14 | 28 | 96)) => {
                    match ch {
                        Some('\u{8}') => acts.push(Act::Del),
                        Some('\n' | '\r') => acts.push(Act::Start),
                        Some(c) if !c.is_control() => acts.push(Act::Char(c)),
                        _ if code == 14 => acts.push(Act::Del),
                        _ if matches!(code, 28 | 96) => acts.push(Act::Start),
                        _ => continue,
                    }
                }
                Event::Typed {
                    code,
                    down,
                    repeat: again,
                    ..
                } => {
                    let bit = typed_button(code);
                    if bit != 0 && down && !again {
                        pace.keys |= bit;
                        pace.press(bit);
                        ui(bit, &mut acts);
                    } else if bit != 0 && !down {
                        pace.keys &= !bit;
                    } else if down && code == 1 {
                        if playing {
                            pause = true;
                        } else {
                            acts.push(Act::B);
                        }
                    } else if code == 15 && playing && con.settings.fast_hold {
                        fast_to = Some(down);
                    } else if down && code == 15 {
                        if playing {
                            fast = true;
                        } else {
                            acts.push(Act::Fast);
                        }
                    } else {
                        continue;
                    }
                }
                _ => continue,
            }
            last_input = now;
            show.poke = true;
        }
        let now = clock(sim_us, sim_base);
        let now_ms = now / 1000;
        con.unix = unix0 + (now / 1_000_000) as i64;
        if exit {
            break End::Exit;
        }
        if battery_at.map_or(true, |t| now.saturating_sub(t) >= 60_000_000) {
            battery_at = Some(now);
            let low = cx
                .battery()
                .is_some_and(|b| b.percent <= LOW_BATTERY && !b.charging);
            if low != con.low_battery {
                con.low_battery = low;
                con.dirty = true;
            }
        }
        if sleep {
            // The power key: write everything down, sleep, and go on where it was.
            if let Some(s) = con.session.as_mut() {
                s.keep(con.unix);
            }
            if con.session.is_some() && !sim {
                // The screen keeps its picture asleep: a poster of the game left.
                con.poster = true;
                con.draw(&mut lcd, now_ms);
                con.poster = false;
                show.look_screen(cx, now_ms, &lcd.c.pixels);
                show.flush(cx, now_ms);
            }
            let _ = cx.platform_mut().display.wait_idle(Duration::from_secs(2));
            if let Some(p) = cx.platform_mut().power.as_mut() {
                let _ = retry_busy(5, Duration::from_millis(300), || p.suspend());
            }
            if !sim {
                let _ = cx
                    .platform_mut()
                    .input
                    .poll(Some(Duration::from_millis(50)));
            }
            pace.touches.clear();
            pace.keys = 0;
            let now = clock(sim_us, sim_base);
            show.screen.resume(cx);
            con.draw(&mut lcd, now / 1000);
            let shot = con.shot();
            show.game_area = pad::game_area(con.front_look());
            show.everything(
                cx,
                con.pic(&shot, &lcd),
                |c| {
                    con.draw_front(c);
                    pad::draw_led(c, led, con.front_look());
                },
                true,
            );
            pace.next = now;
            last_input = now;
            continue;
        }

        let mut go = Go::Stay;
        if con.mode == Mode::Play {
            if fast {
                let look = con.front_look();
                if let Some(s) = con.session.as_mut() {
                    // Each tap a step faster: off, then each speed, then off again.
                    let i = SPEEDS
                        .iter()
                        .position(|v| *v == con.settings.speed)
                        .unwrap_or(0);
                    if !s.fast {
                        s.fast = true;
                        con.settings.speed = SPEEDS[0];
                    } else if i + 1 < SPEEDS.len() {
                        con.settings.speed = SPEEDS[i + 1];
                    } else {
                        s.fast = false;
                    }
                    let on = s.fast;
                    con.save_settings();
                    let r = pad::draw_fast(&mut show.canvas, on, look);
                    show.present(cx, r, KEYS, false);
                }
            }
            if let (Some(on), Some(s)) = (fast_to, con.session.as_mut()) {
                if s.fast != on {
                    s.fast = on;
                    let r = pad::draw_fast(&mut show.canvas, on, s.game.look());
                    show.present(cx, r, KEYS, false);
                }
            }
            let idle = con.settings.idle_min as u64 * 60_000_000;
            if !sim && idle != 0 && now.saturating_sub(last_input) > idle {
                pause = true;
            }
            if pause {
                if let Some(s) = con.session.as_mut() {
                    if con.settings.fast_hold {
                        s.fast = false;
                        fast_finger = None;
                    }
                    s.hold();
                    s.played(now.saturating_sub(play_from));
                }
                con.pause();
                if rewind {
                    con.open_rewind();
                }
                pace.release();
            } else {
                let s = con.session.as_mut().expect("a game is open");
                pace.frames(s, &mut show, cx, &con.settings, now, sim, unix0);
                if now.saturating_sub(last_battery) >= 2_000_000 {
                    last_battery = now;
                    s.keep_battery();
                }
                let mut notice = false;
                // An Advance game slow for a while is offered SPEEDY, once.
                let slow = s.game.advance
                    && !s.fast
                    && pace.speed.is_some_and(|v| v < 90)
                    && options::mode_of(&con.settings) != Some(2)
                    && !con.settings.asked.contains(&s.game.key);
                if !slow {
                    slow_since = None;
                } else if now.saturating_sub(*slow_since.get_or_insert(now)) >= SLOW_US {
                    slow_since = None;
                    con.paused = s.shot();
                    notice = true;
                    pace.release();
                }
                if !sim && now.saturating_sub(last_keep) >= KEEP_EVERY_US {
                    last_keep = now;
                    // Written by the writer's thread: the game does not wait for the storage.
                    s.keep_soon(con.unix);
                }
                if notice {
                    con.go(Mode::Notice);
                }
            }
        } else {
            // A direction held repeats.
            let dirs = pace.held() & 0x0F;
            if dirs == 0 {
                repeat.0 = 0;
            } else if repeat.0 != dirs {
                repeat = (dirs, now_ms + REPEAT_AFTER_MS);
            } else if now_ms >= repeat.1 {
                repeat.1 = now_ms + REPEAT_EVERY_MS;
                acts_of(dirs, &mut acts);
            }
            slow_since = None;
            if con.mode == Mode::Boot && now_ms >= con.boot_ms + BOOT_MS {
                con.after_boot();
            }
            let start_ms = match con.session.as_ref() {
                Some(s) if s.game.advance => ADVANCE_MS,
                Some(s) if s.game.color => START_MS,
                _ => BOOT_MS,
            };
            if con.mode == Mode::Start && now_ms >= con.boot_ms + start_ms && go == Go::Stay {
                go = Go::Play;
            }
            // The rewind key held: a moment further back each step (those of the time
            // that passed, a few at most), and the game plays on from there when it is
            // let go.
            let mut steps = 0;
            while (rew_finger.is_some() || rew_let_go) && now_ms >= rew_next && steps < 8 {
                rew_next += REWIND_HOLD_EVERY_MS;
                steps += 1;
                if matches!(con.mode, Mode::Rewind(_)) {
                    acts.push(Act::Rewind);
                }
            }
            for a in acts {
                go = con.act(a, now_ms);
                if go != Go::Stay {
                    break;
                }
            }
            if rew_let_go && go == Go::Stay && matches!(con.mode, Mode::Rewind(_)) {
                go = con.act(Act::A, now_ms);
            }
            if con.mode == Mode::Shelf {
                con.ask_boxes(sim);
            }
            con.new_boxes();
            if con.mode == Mode::Info {
                con.ask_info(sim);
            }
            con.new_info();
            if con.mode == Mode::Cheats {
                con.ask_cheats(sim);
            }
            con.new_cheats();
        }
        con.cheevo_tick(now_ms);
        // The whole screen driven clean now and then while a game plays, if asked for.
        let clean = con.settings.refresh_min as u64 * 60_000_000;
        if con.mode == Mode::Play
            && go == Go::Stay
            && clean != 0
            && now.saturating_sub(last_clean) >= clean
        {
            last_clean = now;
            let shot = con.shot();
            show.game_area = pad::game_area(con.front_look());
            show.everything(
                cx,
                con.pic(&shot, &lcd),
                |c| {
                    con.draw_front(c);
                    pad::draw_led(c, led, con.front_look());
                },
                true,
            );
        }
        match go {
            Go::Stay => {}
            Go::Exit => break End::Exit,
            Go::Play => {
                con.mode = Mode::Play;
                con.note = None;
                pace.release();
                pace.next = now;
                play_from = now;
                last_clean = now;
                last_input = now;
                show.poke = true;
            }
        }
        if con.mode != Mode::Play {
            if tap_until <= now_ms {
                pace.latch = [0; button::COUNT];
            }
            if con.dirty || con.moving(now_ms) {
                con.dirty = false;
                con.draw(&mut lcd, now_ms);
                if matches!(con.mode, Mode::Boot | Mode::Start) && front == con.front_id() {
                    // An intro: each of its steps goes out whole the moment it is drawn,
                    // as one picture, not paced tile by tile as a game's.
                    show.step_screen(cx, &lcd.c.pixels);
                } else {
                    show.look_screen(cx, now_ms, &lcd.c.pixels);
                }
            }
        }
        // The front: the game's or the console's own.
        if con.front_id() != front || std::mem::take(&mut con.redraw_front) {
            front = con.front_id();
            let shot = con.shot();
            led = con.led(now_ms, last_input / 1000);
            show.game_area = pad::game_area(con.front_look());
            show.everything(
                cx,
                con.pic(&shot, &lcd),
                |c| {
                    con.draw_front(c);
                    pad::draw_led(c, led, con.front_look());
                },
                false,
            );
        }
        show.flush(cx, now_ms);
        // The buttons held, drawn going down and coming up.
        let down = pressed(pace.held(), &pace.latch);
        let fast_on = con.session.as_ref().is_some_and(|s| s.fast) && con.front_id().is_some();
        let look = con.front_look();
        show.buttons(cx, down, fast_on, con.turbo(), look);
        if rew_down && tap_until <= now_ms && rew_finger.is_none() {
            rew_down = false;
            let r = pad::draw_rewind_key(&mut show.canvas, false, con.front_look());
            show.present(cx, r, KEYS, false);
        }
        if shot_down && tap_until <= now_ms {
            shot_down = false;
            let r = pad::draw_shot(&mut show.canvas, false, con.front_look());
            show.present(cx, r, KEYS, false);
        }
        if menu_down && tap_until <= now_ms {
            // MENU, drawn down when touched, comes up again.
            menu_down = false;
            let r = pad::draw_menu(&mut show.canvas, false, con.front_look());
            show.present(cx, r, KEYS, false);
        }
        let want = con.led(now_ms, last_input / 1000);
        if want != led {
            led = want;
            let r = pad::draw_led(&mut show.canvas, led, con.front_look());
            show.present(cx, r, Waveform::Du, false);
        }
    };
    let now = clock(sim_us, sim_base);
    if let Some(s) = con.session.as_mut() {
        if con.mode == Mode::Play {
            s.played(now.saturating_sub(play_from));
        }
        s.keep(unix0 + (now / 1_000_000) as i64);
    }
    if end == End::ScriptEnd {
        // The picture of the sim is taken from the app's own canvas: give it ours, with
        // everything waiting to go out painted in.
        if con.mode != Mode::Play {
            // A look-up under way is waited for (it reads kept lists only, in the sim).
            if con.mode == Mode::Achievements {
                for _ in 0..300 {
                    con.cheevo_tick(now / 1000);
                    if con.ra_rx.is_none() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            if con.mode == Mode::Cheats {
                con.ask_cheats(true);
                for _ in 0..200 {
                    con.new_cheats();
                    if con.cheat_rx.is_none() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            if con.mode == Mode::Info {
                con.ask_info(true);
                for _ in 0..200 {
                    con.new_info();
                    if con.info_rx.is_none() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            con.draw(&mut lcd, now / 1000);
            show.look_screen(cx, now / 1000, &lcd.c.pixels);
        } else if let Some(s) = con.session.as_ref() {
            let mut grey = s.shot();
            let size = s.gb().size();
            if s.fast {
                crate::play::fast_effect(
                    &mut grey,
                    size,
                    con.settings.speed,
                    now / 1000 / crate::play::FAST_STEP_MS,
                );
            }
            if let Some((p, t0)) = &s.popup {
                popup::draw(&mut grey, size, p, (now / 1000).saturating_sub(*t0));
            }
            if let Some(text) = pace.readout(con.settings.speed_view) {
                crate::play::speed_mark(&mut grey, size, &text);
            }
            show.look(cx, now / 1000, size, |b| b.copy_from_slice(&grey));
        }
        show.paint_all();
        let px = show.canvas.pixels.clone();
        let _ = cx.draw_raw_as(Change::Screen, |c| c.pixels.copy_from_slice(&px));
    } else if !sim {
        // Switching off: the screen goes blank and the light goes out.
        lcd.clear();
        show.look_screen(cx, now / 1000, &lcd.c.pixels);
        for step in 0..8 {
            show.flush(cx, now / 1000 + step * 40);
            std::thread::sleep(Duration::from_millis(40));
        }
        for l in [Led::Dim, Led::Off] {
            let r = pad::draw_led(&mut show.canvas, l, con.front_look());
            show.present(cx, r, Waveform::Du, false);
            std::thread::sleep(Duration::from_millis(150));
        }
        let _ = cx.platform_mut().display.wait_idle(Duration::from_secs(2));
    }
    show.screen.close(cx);
    end
}

/// The rewind's effect, as a tape run back: bands of the picture above `top` torn
/// sideways, and streaks across it, different at each `step`; and a large ◀◀.
fn rewind_effect(l: &mut Lcd, top: i32, step: u64) {
    // A small, steady scramble of the step, for where the bands go.
    let mut seed = (step as u32).wrapping_mul(2_654_435_761) ^ 0x9E37_79B9;
    let mut next = |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n.max(1)
    };
    let w = l.c.width as usize;
    for _ in 0..4 {
        let y0 = next(top.max(1) as u32) as i32;
        let h = 8 + next(28) as i32;
        let by = 16 + next(40) as usize;
        for y in y0..(y0 + h).min(top) {
            let row = &mut l.c.pixels[y as usize * w..y as usize * w + SW as usize];
            row.rotate_right(by);
        }
    }
    for _ in 0..3 {
        let y = next(top.max(1) as u32) as i32;
        let white = next(2) == 0;
        l.rect(0, y, SW, 2 + next(4) as i32, !white);
    }
    // ◀◀ in a box at the top left.
    l.window(24, 20, 156, 84);
    l.text_mid("\u{25c0}\u{25c0}", 24, 156, 38, 7, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every option says what it does, in the two lines there is room for. (No console
    /// is made here: one sets what the other tests' games go by.)
    #[test]
    fn every_option_is_explained_in_two_lines() {
        let rows = [
            "KEEP FOR",
            "MODE",
            "DARKNESS",
            "GREYS",
            "CONTRAST",
            "FRAME",
            "DRAW A FRAME",
            "CLEAN SCREEN",
            "START FRESH",
            "FAST FORWARD",
            "\u{25b6}\u{25b6} KEY",
            "\u{25c0}\u{25c0} KEY",
            "PAGE KEYS",
            "SWAP A AND B",
            "LEFT-HANDED",
            "ACHIEVEMENTS",
            "REWIND TAPE",
            "NAP AFTER",
            "HOUR STAMPS",
            "SHELL",
            "BOX ART",
            "FIND GAMES",
            "POWER OFF",
            "SIZE",
            "MOVING IN",
            "MOTION",
            "DIRECT DRIVE",
            "RUN AHEAD",
            "LINES",
            "ACCURACY",
            "WAIT STATES",
            "RECOMPILER",
            "SPEED METER",
        ];
        for name in rows {
            // (Beside the little console of BUTTONS there is less room.)
            let buttons = name.ends_with("KEY")
                || name.ends_with("KEYS")
                || name.contains('A') && name.contains("AND")
                || name == "FAST FORWARD"
                || name == "LEFT-HANDED";
            let width = options::HELP_WIDTH - if buttons { 4 } else { 0 };
            let lines = wrap(help(name), width);
            assert!(!lines.is_empty(), "{name} is not explained");
            assert!(lines.len() <= options::HELP_LINES, "{name}: {lines:?}");
            assert!(lines.iter().all(|l| l.chars().count() <= width), "{name}");
        }
        assert_eq!(wrap("ONE TWO THREE", 7), ["ONE TWO", "THREE"]);
    }

    /// MODE sets the picture's ways together, and says so when they are not one of its.
    #[test]
    fn the_mode_is_the_ways_together() {
        let mut s = Settings::default();
        assert_eq!(options::mode_of(&s), Some(1));
        options::set_mode(&mut s, 2);
        assert!(s.sharp && s.half_lines && s.fast);
        assert_eq!(options::mode_of(&s), Some(2));
        s.run_ahead = 2;
        assert_eq!(options::mode_of(&s), None);
        options::set_mode(&mut s, 0);
        assert!(s.four_greys && !s.quick_looks && s.run_ahead == 0);
    }

    #[test]
    fn times_are_said_shortly() {
        assert_eq!(now_label(100, 130), "JUST NOW");
        assert_eq!(now_label(0, 600), "10 MIN AGO");
        assert_eq!(now_label(0, 7200), "2 HR AGO");
        assert_eq!(now_label(0, 90_000), "YESTERDAY");
        assert_eq!(now_label(0, 3 * 86_400), "3 DAYS AGO");
        assert_eq!(played_label(47 * 60), "47M");
        assert_eq!(played_label(3 * 3600 + 5 * 60), "3H 05M");
        assert_eq!(size_label(32 * 1024), "32 KB");
        assert_eq!(size_label(16 << 20), "16 MB");
        assert_eq!(size_label(3 << 19), "1.5 MB");
    }
}
