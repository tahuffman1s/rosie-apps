//! The options: four pages side by side, as the pages of the booklet that came in the box.
//! PICTURE, BUTTONS and CONSOLE hold what a player changes; WORKSHOP holds every knob of
//! the picture's speed, which PICTURE's MODE sets together.

use super::widgets::{fr, mini, seg, switch};
use super::{Console, Go, Mode, Target};
use crate::lcd::{self, Lcd, SH, SW};
use crate::shelf::{Settings, REFRESHES, REWINDS, SPEEDS};

/// A page of the options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// How a game looks.
    Picture,
    /// The buttons.
    Buttons,
    /// The console itself: the player's name, the rewind, pausing.
    Console,
    /// Every knob of the picture's speed, one by one.
    Workshop,
}

impl Page {
    pub const ALL: [Page; 4] = [Page::Picture, Page::Buttons, Page::Console, Page::Workshop];

    pub fn name(self) -> &'static str {
        match self {
            Page::Picture => "PICTURE",
            Page::Buttons => "BUTTONS",
            Page::Console => "CONSOLE",
            Page::Workshop => "WORKSHOP",
        }
    }

    pub fn named(name: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|p| p.name() == name)
    }
}

/// What an option does is told under the options in at most two lines.
pub const HELP_LINES: usize = 2;
/// The options' box, and how many letters of the help fit on a line of it.
const WX: i32 = 50;
const WW: i32 = SW - 100;
#[cfg(test)]
pub const HELP_WIDTH: usize = ((WW - 88) / 21) as usize;

/// The picture's ways, set together: what MODE chooses between.
pub const MODES: [&str; 3] = ["PRETTY", "BALANCED", "SPEEDY"];
/// The frames around a sharp picture.
pub const FRAMES: [&str; 5] = ["NONE", "CHECKS", "STARS", "WAVES", "MINE"];
/// The console's bodies: the first comes with it, the others are earned (see
/// [`Console::shells`]).
pub const SHELLS: [&str; 3] = ["CLASSIC", "SILVER", "CHARCOAL"];
/// NAP AFTER's choices, in minutes (0: never), in the order shown.
const NAPS: [u32; 4] = [2, 5, 15, 0];

/// The rows whose choices are all shown side by side; the others show the chosen one
/// between two arrows.
const SIDE_BY_SIDE: [&str; 11] = [
    "KEEP FOR",
    "MODE",
    "CONTRAST",
    "FAST FORWARD",
    "\u{25b6}\u{25b6} KEY",
    "\u{25c0}\u{25c0} KEY",
    "SIZE",
    "MOVING IN",
    "LINES",
    "ACCURACY",
    "WAIT STATES",
];

/// What the option called `name` does, in a few words.
pub fn help(name: &str) -> &'static str {
    match name {
        // The picture.
        "KEEP FOR" => "These pages change every game, or only this one.",
        "MODE" => "Pretty looks best. Speedy keeps up with busy games.",
        "DARKNESS" => "Darker or lighter.",
        "GREYS" => "8 is finer. 4 is bold, like the first Game Boy.",
        "CONTRAST" => "Strong is clearest in motion.",
        "FRAME" => "Dresses the edge around a sharp picture.",
        "DRAW A FRAME" => "Draw your own with a finger.",
        "CLEAN SCREEN" => "A quick flash wipes away ghosts.",
        "START FRESH" => "Back to how this page shipped.",
        // The buttons.
        "FAST FORWARD" => "How fast \u{25b6}\u{25b6} goes.",
        "\u{25b6}\u{25b6} KEY" => "Tap to switch, or hold to run.",
        "\u{25c0}\u{25c0} KEY" => "Tap for the tape, or hold to run back.",
        "PAGE KEYS" => "The reader's page keys press A and B.",
        "SWAP A AND B" => "A and B trade places.",
        "LEFT-HANDED" => "Pad on the right, A and B on the left.",
        // The console.
        "ACHIEVEMENTS" => "Sign in to RetroAchievements.",
        "REWIND TAPE" => "How much tape to keep. Off is a touch faster.",
        "NAP AFTER" => "Pauses itself when you wander off.",
        "BOX ART" => "Fetches box art over Wi-Fi, once.",
        "HOUR STAMPS" => "Cheers at 1, 5, 10 hours and on.",
        "SHELL" => "The console's body. Hours played earn more.",
        "FIND GAMES" => "Looks through Books for games again.",
        "POWER OFF" => "Leaves Inkboy. Your game is kept.",
        // The workshop.
        "SIZE" => "Full fills the screen. Sharp is smaller, crisper.",
        "MOVING IN" => "Dots are quickest. Greys look richer, may ghost.",
        "MOTION" => "Quick is smooth, Quick 60 smoother. Steady is calmer.",
        "DIRECT DRIVE" => "Dots turn sooner. Off is a touch cleaner.",
        "RUN AHEAD" => "Hides screen lag. Costs speed.",
        "LINES" => "Half draws every other line. Rougher, quicker.",
        "ACCURACY" => "Fast is quicker. Fussy games may glitch.",
        "WAIT STATES" => "None smooths busy scenes. Works the reader.",
        "RECOMPILER" => "Leave on. Off is only for hunting faults.",
        "SPEED METER" => "Shows speed in the corner. 100% is full.",
        _ => "",
    }
}

/// `text` in lines of at most `width` letters, broken between words.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(l) if l.chars().count() + 1 + word.chars().count() <= width => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

/// The picture's ways as a mode has them: sharp, four greys while moving, quick looks,
/// by speed, direct drive, run ahead, half lines, fast timing, no wait states.
type Ways = (bool, bool, bool, bool, bool, u8, bool, bool, bool);

const WAYS: [Ways; 3] = [
    // PRETTY: every grey while it moves, and the calmer motion.
    (false, true, false, false, true, 0, false, false, false),
    // BALANCED: as the console comes.
    (false, false, true, false, true, 0, false, false, false),
    // SPEEDY: the sharp size, half the lines, the recompiler's quicker timing.
    (true, false, true, false, true, 0, true, true, false),
];

fn ways(s: &Settings) -> Ways {
    (
        s.sharp,
        s.four_greys,
        s.quick_looks,
        s.by_speed,
        s.direct,
        s.run_ahead,
        s.half_lines,
        s.fast,
        s.no_waits,
    )
}

/// The mode `s` is in (see [`MODES`]), if it is one of them.
pub fn mode_of(s: &Settings) -> Option<usize> {
    WAYS.iter().position(|w| *w == ways(s))
}

/// Put `s` into a mode.
pub fn set_mode(s: &mut Settings, mode: usize) {
    (
        s.sharp,
        s.four_greys,
        s.quick_looks,
        s.by_speed,
        s.direct,
        s.run_ahead,
        s.half_lines,
        s.fast,
        s.no_waits,
    ) = WAYS[mode.min(2)];
    // (A mode leaves QUICK at 30 pictures a second: QUICK 60 is the workshop's.)
    s.sixty = false;
}

/// How a row's value is shown.
enum Widget {
    /// A row of square dots, filled up to a step.
    Slider,
    /// Every choice, the chosen one filled.
    Seg(Vec<&'static str>, usize),
    /// The chosen one between two arrows.
    Cycle,
    Switch(bool),
    Plain,
}

impl Console {
    /// The name of the option the cursor is on.
    pub(super) fn option(&self) -> &'static str {
        self.options().get(self.cursor).map_or("", |o| o.0)
    }

    /// The rows of the page open now, and what each is at.
    pub(super) fn options(&self) -> Vec<(&'static str, String)> {
        // Whether a game is open, and whether it is an Advance game. What only an
        // Advance game has is shown on the shelf and with one open.
        let game = self.session.as_ref().map(|s| s.game.advance);
        let adv = game != Some(false);
        let mut rows: Vec<&'static str> = Vec::new();
        match self.page {
            Page::Picture => {
                if game.is_some() {
                    rows.push("KEEP FOR");
                }
                rows.push("MODE");
                if adv {
                    rows.extend(["DARKNESS", "GREYS", "CONTRAST"]);
                    if self.settings.sharp {
                        rows.push("FRAME");
                        if self.settings.frame as usize == FRAMES.len() - 1 {
                            rows.push("DRAW A FRAME");
                        }
                    }
                }
                rows.extend(["CLEAN SCREEN", "START FRESH"]);
            }
            Page::Buttons => rows.extend([
                "FAST FORWARD",
                "\u{25b6}\u{25b6} KEY",
                "\u{25c0}\u{25c0} KEY",
                "PAGE KEYS",
                "SWAP A AND B",
                "LEFT-HANDED",
            ]),
            Page::Console => {
                rows.extend(["ACHIEVEMENTS", "REWIND TAPE", "NAP AFTER", "HOUR STAMPS"]);
                if self.shells().len() > 1 {
                    rows.push("SHELL");
                }
                if game.is_none() {
                    rows.extend(["BOX ART", "FIND GAMES", "POWER OFF"]);
                }
            }
            Page::Workshop => {
                if adv {
                    rows.push("SIZE");
                }
                rows.extend(["MOVING IN", "MOTION", "DIRECT DRIVE", "RUN AHEAD"]);
                if adv {
                    rows.extend(["LINES", "ACCURACY", "WAIT STATES", "RECOMPILER"]);
                }
                rows.push("SPEED METER");
            }
        }
        rows.into_iter().map(|r| (r, self.value(r))).collect()
    }

    /// The bodies the console may wear: more as more is played, all of them once the
    /// code was pressed on the shelf.
    pub(super) fn shells(&self) -> Vec<&'static str> {
        let hours = self.total_s / 3600;
        let n = match hours {
            _ if self.settings.secret => 3,
            0..=9 => 1,
            10..=49 => 2,
            _ => 3,
        };
        SHELLS[..n].to_vec()
    }

    /// The choices of a row, and which one it is at (past the last when at none of them).
    fn choices(&self, name: &str) -> Option<(Vec<&'static str>, usize)> {
        let s = &self.settings;
        let at = |list: &[u32], v: u32| list.iter().position(|x| *x == v).unwrap_or(0);
        Some(match name {
            "KEEP FOR" => (vec!["ALL GAMES", "THIS GAME"], self.own as usize),
            "MODE" => (MODES.to_vec(), mode_of(s).unwrap_or(MODES.len())),
            "GREYS" => (vec!["4", "8"], (s.greys != 4) as usize),
            "CONTRAST" => (vec!["SOFT", "NORMAL", "STRONG"], s.contrast.min(2) as usize),
            "FRAME" => (FRAMES.to_vec(), (s.frame as usize).min(FRAMES.len() - 1)),
            "CLEAN SCREEN" => (
                vec!["OFF", "1 MIN", "5 MIN", "15 MIN"],
                at(&REFRESHES, s.refresh_min),
            ),
            "FAST FORWARD" => (vec!["\u{d7}2", "\u{d7}3", "\u{d7}5"], at(&SPEEDS, s.speed)),
            "\u{25b6}\u{25b6} KEY" => (vec!["TAP", "HOLD"], s.fast_hold as usize),
            "\u{25c0}\u{25c0} KEY" => (vec!["TAP", "HOLD"], s.rewind_hold as usize),
            "REWIND TAPE" => (vec!["2 MIN", "1 MIN", "OFF"], at(&REWINDS, s.rewind_s)),
            "NAP AFTER" => (
                vec!["2 MIN", "5 MIN", "15 MIN", "NEVER"],
                at(&NAPS, s.idle_min),
            ),
            "SHELL" => {
                let list = self.shells();
                let n = list.len();
                (list, (s.shell as usize).min(n - 1))
            }
            "SIZE" => (vec!["FULL", "SHARP"], s.sharp as usize),
            "MOVING IN" => (vec!["DOTS", "GREYS"], s.four_greys as usize),
            "MOTION" => (
                vec!["QUICK", "QUICK 60", "STEADY", "BY SPEED"],
                match (s.quick_looks, s.by_speed) {
                    (_, true) => 3,
                    (true, _) => s.sixty as usize,
                    _ => 2,
                },
            ),
            "RUN AHEAD" => (vec!["OFF", "1", "2", "3"], s.run_ahead.min(3) as usize),
            "LINES" => (vec!["ALL", "HALF"], s.half_lines as usize),
            "ACCURACY" => (vec!["ACCURATE", "FAST"], s.fast as usize),
            "WAIT STATES" => (vec!["NORMAL", "NONE"], s.no_waits as usize),
            "RECOMPILER" => (
                vec!["ON", "CHECKED", "OFF"],
                match (s.recompile, s.recompile_check) {
                    (false, _) => 2,
                    (true, true) => 1,
                    _ => 0,
                },
            ),
            "SPEED METER" => (
                crate::play::SPEED_VIEWS.to_vec(),
                s.speed_view.min(3) as usize,
            ),
            _ => return None,
        })
    }

    /// Whether a row is a switch, and if so whether it is on.
    fn switched(&self, name: &str) -> Option<bool> {
        let s = &self.settings;
        Some(match name {
            "PAGE KEYS" => s.page_keys,
            "SWAP A AND B" => s.swap_ab,
            "LEFT-HANDED" => s.lefty,
            "BOX ART" => s.art,
            "HOUR STAMPS" => s.milestones,
            "DIRECT DRIVE" => s.direct,
            _ => return None,
        })
    }

    /// What a row is at, in words.
    fn value(&self, name: &'static str) -> String {
        if let Some(on) = self.switched(name) {
            return if on { "ON" } else { "OFF" }.into();
        }
        if let Some((list, at)) = self.choices(name) {
            return list.get(at).copied().unwrap_or("CUSTOM").into();
        }
        match name {
            "DARKNESS" => self.settings.shade.to_string(),
            "ACHIEVEMENTS" => self
                .ra
                .as_ref()
                .map_or("SIGN IN".to_string(), |l| lcd::cut(&l.user, 10)),
            "START FRESH" if self.reset_armed == Some(self.page) => "SURE?".into(),
            _ => String::new(),
        }
    }

    fn widget(&self, name: &str) -> Widget {
        if name == "DARKNESS" {
            return Widget::Slider;
        }
        if let Some(on) = self.switched(name) {
            return Widget::Switch(on);
        }
        match self.choices(name) {
            Some((list, at)) if SIDE_BY_SIDE.contains(&name) && at < list.len() => {
                Widget::Seg(list, at)
            }
            Some(_) => Widget::Cycle,
            None => Widget::Plain,
        }
    }

    /// A row put at one of its choices.
    pub(super) fn set_choice(&mut self, name: &str, i: usize) {
        let s = &mut self.settings;
        match name {
            "KEEP FOR" => {
                self.own = i == 1;
                // Every game's again: this one's own are given up.
                if let (false, Some(shelf)) = (self.own, self.shelf_options) {
                    shelf.put(s);
                }
            }
            "MODE" => set_mode(s, i),
            "GREYS" => s.greys = if i == 0 { 4 } else { 8 },
            "CONTRAST" => s.contrast = i.min(2) as u8,
            "FRAME" => s.frame = i as u8,
            "CLEAN SCREEN" => s.refresh_min = REFRESHES[i.min(REFRESHES.len() - 1)],
            "FAST FORWARD" => s.speed = SPEEDS[i.min(SPEEDS.len() - 1)],
            "\u{25b6}\u{25b6} KEY" => s.fast_hold = i == 1,
            "\u{25c0}\u{25c0} KEY" => s.rewind_hold = i == 1,
            "REWIND TAPE" => s.rewind_s = REWINDS[i.min(REWINDS.len() - 1)],
            "NAP AFTER" => s.idle_min = NAPS[i.min(NAPS.len() - 1)],
            "SHELL" => {
                s.shell = i as u8;
                self.redraw_front = true;
            }
            "SIZE" => s.sharp = i == 1,
            "MOVING IN" => s.four_greys = i == 1,
            "MOTION" => {
                (s.quick_looks, s.sixty, s.by_speed) = [
                    (true, false, false),
                    (true, true, false),
                    (false, false, false),
                    (false, false, true),
                ][i.min(3)]
            }
            "RUN AHEAD" => s.run_ahead = i.min(3) as u8,
            "LINES" => s.half_lines = i == 1,
            "ACCURACY" => s.fast = i == 1,
            "WAIT STATES" => s.no_waits = i == 1,
            "RECOMPILER" => {
                (s.recompile, s.recompile_check) =
                    [(true, false), (true, true), (false, false)][i.min(2)]
            }
            "SPEED METER" => s.speed_view = i.min(3) as u8,
            _ => return,
        }
        self.changed();
    }

    fn toggle(&mut self, name: &str) {
        let s = &mut self.settings;
        match name {
            "PAGE KEYS" => s.page_keys = !s.page_keys,
            "SWAP A AND B" => s.swap_ab = !s.swap_ab,
            "LEFT-HANDED" => {
                s.lefty = !s.lefty;
                self.redraw_front = true;
            }
            "BOX ART" => {
                s.art = !s.art;
                self.boxes_rx = None;
                self.boxes_asked = false;
            }
            "HOUR STAMPS" => s.milestones = !s.milestones,
            "DIRECT DRIVE" => s.direct = !s.direct,
            _ => return,
        }
        self.changed();
    }

    /// An option changed: it takes effect, shows in the picture behind, and is kept.
    fn changed(&mut self) {
        self.apply_options();
        self.repaint_paused();
        self.save_settings();
        // (The rows may have changed with it.)
        self.cursor = self.cursor.min(self.options().len().saturating_sub(1));
    }

    /// The row under the cursor a step on, or back.
    pub(super) fn step_option(&mut self, on: bool) {
        let name = self.option();
        self.reset_armed = None;
        if name == "DARKNESS" {
            let s = self.settings.shade;
            self.set_shade(if on { s + 1 } else { s.saturating_sub(1) });
            self.save_settings();
        } else if self.switched(name).is_some() {
            self.toggle(name);
        } else if let Some((list, at)) = self.choices(name) {
            let n = list.len();
            let to = match (at >= n, on) {
                // At none of them: to the middle one.
                (true, _) => n / 2,
                (_, true) => (at + 1) % n,
                _ => (at + n - 1) % n,
            };
            self.set_choice(name, to);
        }
    }

    /// The row under the cursor, chosen.
    pub(super) fn choose_option(&mut self) -> Go {
        let name = self.option();
        if name != "START FRESH" {
            self.reset_armed = None;
        }
        match name {
            "START FRESH" if self.reset_armed == Some(self.page) => {
                self.reset_armed = None;
                self.start_fresh();
            }
            "START FRESH" => self.reset_armed = Some(self.page),
            "DRAW A FRAME" => self.go(Mode::Doodle),
            "ACHIEVEMENTS" if self.ra.is_some() => {
                crate::retro::forget_login(&self.data);
                self.ra = None;
                self.ra_for = None;
                self.ra_rx = None;
                self.ra_set = None;
                if let Some(s) = self.session.as_mut() {
                    s.set_cheevos(Vec::new());
                }
                self.note = Some("Signed out.".into());
            }
            "ACHIEVEMENTS" => self.open_login(),
            "FIND GAMES" => {
                self.rescan();
                let n = self.games.iter().filter(|g| g.path.is_some()).count();
                self.note = Some(match n {
                    0 => "No games found.".into(),
                    1 => "1 game found.".into(),
                    n => format!("{n} games found."),
                });
            }
            "POWER OFF" => return Go::Exit,
            _ => self.step_option(true),
        }
        Go::Stay
    }

    /// PICTURE as it came: how a game looks, and the mode it moves in.
    fn start_fresh(&mut self) {
        let d = Settings::default();
        let s = &mut self.settings;
        s.shade = d.shade;
        s.greys = d.greys;
        s.contrast = d.contrast;
        s.refresh_min = d.refresh_min;
        s.frame = d.frame;
        set_mode(s, 1);
        self.changed();
        self.note = Some("Picture reset.".into());
    }

    /// A page of the options open, the cursor on the row called `row`.
    pub(super) fn open_options(&mut self, page: Page, row: &str) {
        self.go(Mode::Options);
        self.page = page;
        self.cursor = self.options().iter().position(|o| o.0 == row).unwrap_or(0);
    }

    /// The options' page called `name` open, the cursor on row `row` (for the demos).
    pub fn show_page(&mut self, name: &str, row: usize) {
        if let Some(page) = Page::named(name) {
            self.open_options(page, "");
            self.cursor = row.min(self.options().len().saturating_sub(1));
        }
    }

    /// The page after this one, or before it.
    pub(super) fn turn_page(&mut self, on: bool) {
        let n = Page::ALL.len();
        let at = Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0);
        self.page = Page::ALL[if on { at + 1 } else { at + n - 1 } % n];
        self.cursor = 0;
        self.reset_armed = None;
    }

    /// The options: the pages' names across the top, the rows of the open one, and under
    /// them what the chosen row does.
    pub(super) fn draw_options(&mut self, l: &mut Lcd) {
        let items = self.options();
        let n = items.len().max(1) as i32;
        let (x, w) = (WX, WW);
        // (Over a picture being tried: at the foot of the screen, and lower.)
        let foot = self.tries_picture();
        let head = 78;
        let folio = if l.h >= SH && !foot { 40 } else { 0 };
        let room = l.h - 16 - head - folio - 14;
        let mut help_h = 100;
        if (room - help_h) / n < 30 {
            help_h = 0;
        }
        let row = ((room - help_h) / n).min(if foot { 44 } else { 58 });
        let size = if row >= 40 { 4 } else { 3 };
        let h = head + n * row + help_h + folio + 14;
        let y = if foot { l.h - h - 8 } else { (l.h - h) / 2 };
        l.window(x, y, w, h);
        let tw = (w - 40) / 4;
        for (i, p) in Page::ALL.iter().enumerate() {
            let tx = x + 20 + i as i32 * tw;
            if *p == self.page {
                l.rect(tx, y + 20, tw, 46, true);
            } else {
                fr(l, tx, y + 20, tw, 46, 3, true);
            }
            l.text_mid(p.name(), tx, tw, y + 36, 2, *p != self.page);
            self.targets.push(((tx, y + 10, tw, 60), Target::Tab(i)));
        }
        l.rect(x + 20, y + 66, w - 40, 4, true);
        let right = x + w - 44;
        for (i, (name, value)) in items.iter().enumerate() {
            let ry = y + head + i as i32 * row;
            let chosen = i == self.cursor;
            if chosen {
                l.rect(x + 20, ry, w - 40, row - 4, true);
            }
            let ty = ry + (row - 4 - 7 * size) / 2;
            l.text(name, x + 44, ty, size, !chosen);
            let ch = (row - 14).min(30);
            let cy = ry + (row - 4 - ch) / 2;
            match self.widget(name) {
                Widget::Slider => {
                    let steps = crate::machine::SHADES as i32;
                    let (cell, gap) = (20.min(ch), 6);
                    let sx = right - (steps * (cell + gap) - gap);
                    let sy = ry + (row - 4 - cell) / 2;
                    for k in 0..steps {
                        let cx = sx + k * (cell + gap);
                        l.rect(cx, sy, cell, cell, !chosen);
                        if k > self.settings.shade as i32 {
                            l.rect(cx + 4, sy + 4, cell - 8, cell - 8, chosen);
                        }
                        self.targets
                            .push(((cx - gap / 2, ry, cell + gap, row), Target::Shade(k as u8)));
                    }
                }
                Widget::Seg(list, at) => {
                    for (k, r) in seg(l, right, cy, ch, &list, at, chosen)
                        .into_iter()
                        .enumerate()
                    {
                        self.targets.push((r, Target::Pick(i, k)));
                    }
                }
                Widget::Cycle => {
                    let t = format!("\u{25c0} {value} \u{25b6}");
                    l.text(
                        &t,
                        right - lcd::width(&t, 3),
                        ry + (row - 4 - 21) / 2,
                        3,
                        !chosen,
                    );
                }
                Widget::Switch(on) => switch(l, right, cy, ch, on, chosen),
                Widget::Plain if !value.is_empty() => {
                    l.text(value, right - lcd::width(value, size), ty, size, !chosen);
                }
                Widget::Plain => {}
            }
            self.targets
                .push(((x + 10, ry, w - 20, row), Target::Row(i)));
        }
        if help_h > 0 {
            let ty = y + head + n * row + 4;
            l.rect(x + 24, ty, w - 48, 2, true);
            let name = items.get(self.cursor).map_or("", |i| i.0);
            let mut tx = x + 44;
            if self.page == Page::Buttons {
                // The console as it is held, the button last pressed lit.
                mini(l, tx, ty + 12, 2, self.settings.lefty, self.pressed);
                tx += 84;
            }
            let width = ((x + w - 44 - tx) / 21) as usize;
            for (i, line) in wrap(help(name), width).iter().take(HELP_LINES).enumerate() {
                l.text(line, tx, ty + 22 + i as i32 * 36, 3, true);
            }
        }
        if folio > 0 {
            let fy = y + h - 40;
            l.rect(x + 24, fy - 12, w - 48, 2, true);
            l.text(
                "\u{25c0} PAGE KEYS TURN THE PAGE \u{25b6}",
                x + 44,
                fy,
                2,
                true,
            );
            let at = Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0);
            let page = format!("{}/{}", at + 1, Page::ALL.len());
            l.text(&page, right - lcd::width(&page, 2), fy, 2, true);
        }
    }

    /// What a game that is slow may be offered: SPEEDY, for it alone.
    pub(super) fn make_speedy(&mut self) {
        self.own = true;
        set_mode(&mut self.settings, 2);
        self.changed();
    }
}
