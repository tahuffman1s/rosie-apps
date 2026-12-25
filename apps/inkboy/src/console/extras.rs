//! The questions of the first start, the word about a slow game, the player's card, the
//! album as a strip from a printer, and the poster left on the panel while the reader
//! sleeps.

use super::options::{set_mode, MODES};
use super::widgets::{fr, keys, mini, pat, ring};
use super::{fit, played_label, Act, Console, Go, Mode, Target, MILESTONES};
use crate::lcd::{self, Lcd, SW};
use crate::pad;
use crate::pixel;
use rosie_app::rosie_ui::theme::INK;

/// The year, month and day of a time (seconds since 1970, by the reader's clock).
pub fn civil(unix: i64) -> (i64, u32, u32) {
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

pub const MONTHS: [&str; 12] = [
    "JANUARY",
    "FEBRUARY",
    "MARCH",
    "APRIL",
    "MAY",
    "JUNE",
    "JULY",
    "AUGUST",
    "SEPTEMBER",
    "OCTOBER",
    "NOVEMBER",
    "DECEMBER",
];

fn days_in(year: i64, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The questions asked the first time the console is switched on.
const QUESTIONS: [(&str, &[&str]); 3] = [
    ("Which thumb takes the pad?", &["LEFT", "RIGHT"]),
    ("Looks or speed?", &MODES),
    (
        "Should the reader's page keys press A and B?",
        &["YES", "NO"],
    ),
];

impl Console {
    /// The console is on: to the shelf, by way of its questions the first time.
    pub(super) fn after_boot(&mut self) {
        if self.settings.greeted {
            self.go(Mode::Shelf);
        } else {
            self.go(Mode::Hello(0));
        }
    }

    fn hello_at(&self, step: u8) -> usize {
        match step {
            0 => self.settings.lefty as usize,
            1 => super::options::mode_of(&self.settings).unwrap_or(1),
            _ => !self.settings.page_keys as usize,
        }
    }

    pub(super) fn hello_act(&mut self, step: u8, act: Act) {
        let n = QUESTIONS[step as usize].1.len();
        let at = self.hello_at(step);
        let to = match act {
            Act::Left | Act::Up | Act::Prev => (at + n - 1) % n,
            Act::Right | Act::Down | Act::Next => (at + 1) % n,
            // (A touch on an answer: it is chosen and said yes to.)
            Act::A | Act::Start => self.cursor.min(n - 1),
            _ => at,
        };
        if to != at {
            match step {
                0 => {
                    self.settings.lefty = to == 1;
                    self.redraw_front = true;
                }
                1 => set_mode(&mut self.settings, to),
                _ => self.settings.page_keys = to == 0,
            }
            self.apply_options();
        }
        self.cursor = to;
        match act {
            Act::A | Act::Start if step as usize + 1 < QUESTIONS.len() => {
                self.mode = Mode::Hello(step + 1);
                self.cursor = self.hello_at(step + 1);
            }
            Act::B if step > 0 => {
                self.mode = Mode::Hello(step - 1);
                self.cursor = self.hello_at(step - 1);
            }
            // The last one answered, or all of them skipped: not asked again.
            Act::A | Act::Start | Act::B | Act::Menu | Act::Select => {
                self.settings.greeted = true;
                self.save_settings();
                self.go(Mode::Shelf);
            }
            _ => {}
        }
    }

    pub(super) fn draw_hello(&mut self, l: &mut Lcd, step: u8) {
        l.clear();
        l.window(30, 30, SW - 60, l.h - 60);
        let (question, answers) = QUESTIONS[step as usize];
        l.text_mid(
            if step == 0 { "Hello!" } else { "And..." },
            30,
            SW - 60,
            70,
            6,
            true,
        );
        for (i, line) in lcd::wrap(question, 30, 2).iter().enumerate() {
            l.text_mid(line, 30, SW - 60, 150 + i as i32 * 34, 3, true);
        }
        let at = self.hello_at(step);
        let n = answers.len() as i32;
        let (w, gap) = (200, 24);
        let x0 = (SW - n * w - (n - 1) * gap) / 2;
        for (i, name) in answers.iter().enumerate() {
            let x = x0 + i as i32 * (w + gap);
            let (y, h) = (236, 300);
            if i == at {
                l.frame(x, y, w, h, 8);
            } else {
                fr(l, x, y, w, h, 3, true);
            }
            match step {
                // The console as it will be held.
                0 => mini(l, x + 40, y + 26, 4, i == 1, 0),
                1 => {
                    // How its picture will be: every grey, or fewer and quicker.
                    pat(l, x + 30, y + 30, w - 60, 150, [1u8, 8, 3][i]);
                    l.frame(x + 30, y + 30, w - 60, 150, 4);
                    let word = ["Every grey", "A bit of both", "Never late"][i];
                    l.text_mid(word, x, w, y + 208, 2, true);
                }
                _ => {
                    let (sw, sh) = pixel::sprite_size(&pixel::CART, 8);
                    if i == 0 {
                        pixel::sprite(&mut l.c, &pixel::CART, x + (w - sw) / 2, y + 50, 8);
                    } else {
                        fr(l, x + (w - sw) / 2, y + 50, sw, sh, 4, true);
                    }
                    let word = ["They play", "They rest"][i];
                    l.text_mid(word, x, w, y + 208, 2, true);
                }
            }
            l.text_mid(name, x, w, y + 250, 3, true);
            self.targets.push(((x, y, w, h), Target::Row(i)));
        }
        keys(
            l,
            30,
            SW - 60,
            566,
            &[("A", "YES"), ("B", if step == 0 { "SKIP" } else { "BACK" })],
        );
        for i in 0..QUESTIONS.len() as i32 {
            l.rect(364 + i * 28, 630, 16, 16, true);
            if i != step as i32 {
                l.rect(368 + i * 28, 634, 8, 8, false);
            }
        }
    }

    /// A game that runs slowly is offered SPEEDY, once: yes or no, it plays on.
    pub(super) fn notice_act(&mut self, act: Act) -> Go {
        let yes = match act {
            Act::A | Act::Start => true,
            Act::B | Act::Menu | Act::Select => false,
            _ => return Go::Stay,
        };
        if let Some(key) = self.session.as_ref().map(|s| s.game.key.clone()) {
            self.settings.asked.insert(key);
        }
        if yes {
            self.make_speedy();
        } else {
            self.save_settings();
        }
        Go::Play
    }

    pub(super) fn draw_notice(&mut self, l: &mut Lcd) {
        l.game(&self.paused, 0, 0, SW, l.h);
        l.window(60, 30, SW - 120, 236);
        pixel::sprite(&mut l.c, &pixel::HERO, 96, 70, 8);
        l.text("This one's struggling.", 230, 66, 3, true);
        l.text("Switch to SPEEDY", 230, 112, 3, true);
        l.text("for this game?", 230, 146, 3, true);
        let x = super::widgets::key(l, 230, 200, "A", "YES");
        super::widgets::key(l, x, 200, "B", "NOT NOW");
        self.targets
            .push(((60, 30, (SW - 120) / 2, 236), Target::Act(Act::A)));
        self.targets
            .push(((SW / 2, 30, (SW - 120) / 2, 236), Target::Act(Act::B)));
    }

    /// What has been played, as a card: the time and the games, a stamp for each round
    /// number of hours, and one for each day of this month a game was played on.
    pub(super) fn draw_card(&mut self, l: &mut Lcd) {
        l.clear();
        let keys_of: Vec<(String, String)> = self
            .games
            .iter()
            .map(|g| (g.key.clone(), g.name.clone()))
            .collect();
        let (mut total, mut played, mut top) = (0u64, 0usize, (0u64, String::new()));
        for (key, name) in &keys_of {
            let seconds = self.meta(key).seconds;
            total += seconds;
            played += (seconds > 0) as usize;
            if seconds > top.0 {
                top = (seconds, name.clone());
            }
        }
        l.rect(34, 30, SW - 52, l.h - 52, true);
        l.rect(22, 18, SW - 52, l.h - 52, false);
        l.frame(22, 18, SW - 52, l.h - 52, 6);
        l.rect(28, 24, SW - 64, 60, true);
        l.text("PLAYER CARD", 50, 40, 4, false);
        let name = self
            .ra
            .as_ref()
            .map_or("INKBOY".to_string(), |r| lcd::cut(&r.user, 10));
        l.text(&name, SW - 56 - lcd::width(&name, 3), 44, 3, false);
        pat(l, 50, 106, 180, 180, 9);
        l.frame(50, 106, 180, 180, 4);
        pixel::sprite(&mut l.c, &pixel::HERO, 68, 124, 12);
        let (year, month, _) = civil(self.settings.since + self.utc_offset);
        let since = match self.settings.since {
            0 => "-".to_string(),
            _ => {
                let m = MONTHS[month as usize - 1];
                format!("{}{} {year}", &m[..1], m[1..].to_lowercase())
            }
        };
        let rows = [
            (
                "PLAYED",
                if total == 0 {
                    "Not yet".into()
                } else {
                    played_label(total)
                },
            ),
            (
                "TOP GAME",
                if top.0 == 0 {
                    "-".into()
                } else {
                    lcd::cut(&top.1, 17)
                },
            ),
            ("GAMES", format!("{played} of {}", keys_of.len())),
            ("SINCE", since),
        ];
        for (i, (k, v)) in rows.iter().enumerate() {
            l.text(k, 260, 112 + i as i32 * 46, 2, true);
            l.text(v, 400, 106 + i as i32 * 46, 3, true);
        }
        pixel::dotted(&mut l.c, 50, 308, SW - 110, 4, INK);
        l.text("HOUR STAMPS", 50, 330, 2, true);
        for (i, hours) in MILESTONES.iter().take(7).enumerate() {
            let full = total >= hours * 3600;
            ring(
                l,
                92 + i as i32 * 98,
                400,
                40,
                &format!("{hours}H"),
                2,
                full,
            );
        }
        pixel::dotted(&mut l.c, 50, 462, SW - 110, 4, INK);
        let (year, month, _) = civil(self.unix + self.utc_offset);
        let first = (self.unix + self.utc_offset).div_euclid(86_400)
            - (civil(self.unix + self.utc_offset).2 as i64 - 1);
        let n = days_in(year, month);
        let on = |d: u32| self.settings.days.contains(&(first + d as i64 - 1));
        let count = (1..=n).filter(|d| on(*d)).count();
        let head = format!(
            "{} \u{b7} {count} {} PLAYED",
            MONTHS[month as usize - 1],
            if count == 1 { "DAY" } else { "DAYS" }
        );
        l.text(&head, 50, 484, 2, true);
        for d in 1..=n {
            let k = d as i32 - 1;
            let (cx, cy) = (70 + (k % 16) * 43, 540 + (k / 16) * 60);
            pixel::disc(&mut l.c, cx, cy, 18, 2, INK);
            if on(d) {
                l.text_mid("\u{2605}", cx - 18, 36, cy - 7, 2, false);
            } else {
                pixel::disc(&mut l.c, cx, cy, 15, 1, 255);
                l.text_mid(&d.to_string(), cx - 18, 36, cy - 4, 1, true);
            }
        }
        // Anywhere closes it.
        self.targets.push(((0, 0, SW, l.h), Target::Act(Act::B)));
    }

    /// The screenshots as a strip from a little printer: the one chosen whole, its name
    /// and day under it, the next one torn off part of the way down.
    pub(super) fn draw_strip(&mut self, l: &mut Lcd, i: usize) {
        l.clear();
        pat(l, 0, 0, SW, l.h, 8);
        l.rect(150, 0, 500, 40, true);
        let (px, pw) = (190, 420);
        let foot = l.h - 56;
        l.rect(px, 40, pw, foot - 40, false);
        l.rect(px, 40, 3, foot - 40, true);
        l.rect(px + pw - 3, 40, 3, foot - 40, true);
        if self.album.is_empty() {
            l.text_mid("No pictures yet.", px, pw, 150, 3, true);
            l.text_mid("The camera key takes one", px, pw, 200, 2, true);
            l.text_mid("while you play.", px, pw, 226, 2, true);
        }
        let mut y = 72;
        for k in [i, i + 1] {
            let Some(path) = self.album.get(k).cloned() else {
                break;
            };
            if !self.album_imgs.iter().any(|(at, _)| *at == k) {
                if let Some(img) = std::fs::read(&path)
                    .ok()
                    .and_then(|b| crate::art::grey_png(&b))
                {
                    self.album_imgs.push((k, img));
                    if self.album_imgs.len() > 3 {
                        self.album_imgs.remove(0);
                    }
                }
            }
            let h = match self.album_imgs.iter().find(|(at, _)| *at == k) {
                Some((_, img)) => {
                    let (w, h) = fit(img, 340, 320);
                    l.image(img, px + (pw - w) / 2, y, w, h);
                    l.frame(px + (pw - w) / 2 - 4, y - 4, w + 8, h + 8, 4);
                    h
                }
                None => {
                    l.text_mid("THIS ONE CANNOT BE SHOWN", px, pw, y + 100, 2, true);
                    220
                }
            };
            let name = path.file_stem().map(|n| n.to_string_lossy().to_string());
            let day = self.album_when.get(k).map_or(String::new(), |t| {
                let (_, m, d) = civil(*t + self.utc_offset);
                format!("{d} {}", &MONTHS[m as usize - 1][..3])
            });
            l.text(
                &lcd::cut(&name.unwrap_or_default(), 18),
                px + 40,
                y + h + 18,
                2,
                true,
            );
            l.text(
                &day,
                px + pw - 40 - lcd::width(&day, 2),
                y + h + 18,
                2,
                true,
            );
            pixel::dotted(&mut l.c, px + 10, y + h + 50, pw - 20, 4, INK);
            y += h + 76;
        }
        // The torn edge, and the table under it.
        let edge = foot - 44;
        for t in 0..pw / 20 {
            for k in 0..20 {
                let d = if t % 2 == 0 { k } else { 20 - k };
                l.rect(px + t * 20 + k, edge + d, 1, foot - edge - d, false);
            }
        }
        pat(l, px, edge + 22, pw, foot - edge - 22, 8);
        l.rect(0, foot, SW, l.h - foot, false);
        l.rect(0, foot, SW, 3, true);
        let count = format!("{}/{}", i + 1, self.album.len());
        l.text(&count, SW - 30 - lcd::width(&count, 2), foot + 22, 2, true);
        keys(
            l,
            0,
            SW - 80,
            foot + 16,
            &[("UP/DOWN", "ROLL"), ("A", "FULL SIZE"), ("B", "BACK")],
        );
        self.targets
            .push(((0, 0, SW, l.h / 3), Target::Act(Act::Up)));
        self.targets
            .push(((0, l.h / 3, SW, l.h / 3), Target::Act(Act::A)));
        self.targets
            .push(((0, l.h - l.h / 3, SW, l.h / 3), Target::Act(Act::Down)));
    }

    /// What stays on the panel while the reader sleeps with a game open: where the game
    /// is, and that it is kept.
    pub fn draw_poster(&mut self, l: &mut Lcd) {
        let Some(s) = self.session.as_ref() else {
            return;
        };
        let shot = if self.mode == Mode::Play {
            s.shot()
        } else {
            self.paused.clone()
        };
        let name = lcd::cut(&s.game.name, 24);
        let time = played_label(s.played_seconds());
        l.rect(0, 0, SW, l.h, true);
        let v = pad::View::for_len(shot.len());
        let ph = l.h - 250;
        let pw = (ph as usize * v.w / v.h) as i32;
        let (x, y) = ((SW - pw) / 2, 40);
        l.rect(x - 10, y - 10, pw + 20, ph + 20, false);
        l.game(&shot, x, y, pw, ph);
        l.text_mid("PAUSED", 0, SW, l.h - 178, 6, false);
        l.text_mid(&format!("{name} \u{b7} {time}"), 0, SW, l.h - 104, 3, false);
        l.text_mid("Saved. Press POWER to carry on.", 0, SW, l.h - 56, 2, false);
    }
}

impl Console {
    /// The frame the player drew, read from its file.
    pub(super) fn load_doodle(&mut self) {
        let n = pad::DOODLE_W * pad::DOODLE_H;
        self.doodle = std::fs::read(self.data.join("frame.bin"))
            .ok()
            .filter(|d| d.len() == n)
            .unwrap_or_else(|| vec![0; n]);
        pad::set_doodle(&self.doodle);
    }

    /// A finger on the frame being drawn: the squares under it are white.
    pub(super) fn doodle_at(&mut self, x: i32, y: i32) {
        let (cx, cy) = (x / pad::DOODLE as i32, y / pad::DOODLE as i32);
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (px, py) = (cx + dx, cy + dy);
            if px >= 0 && py >= 0 && (px as usize) < pad::DOODLE_W && (py as usize) < pad::DOODLE_H
            {
                self.doodle[py as usize * pad::DOODLE_W + px as usize] = 1;
            }
        }
        self.dirty = true;
    }

    /// A wipes the frame clean; any other button is done with it.
    pub(super) fn doodle_act(&mut self, act: Act) {
        if self.doodle.len() != pad::DOODLE_W * pad::DOODLE_H {
            self.load_doodle();
        }
        match act {
            Act::A => self.doodle.fill(0),
            Act::Up | Act::Down | Act::Left | Act::Right => {}
            _ => {
                let _ = std::fs::write(self.data.join("frame.bin"), &self.doodle);
                pad::set_doodle(&self.doodle);
                self.go(Mode::Options);
                self.show_page("PICTURE", 0);
                self.cursor = self
                    .options()
                    .iter()
                    .position(|o| o.0 == "DRAW A FRAME")
                    .unwrap_or(0);
            }
        }
    }

    /// The frame as it is drawn: the black edge with what is drawn on it, and where the
    /// game's picture goes.
    pub(super) fn draw_doodle(&mut self, l: &mut Lcd) {
        if self.doodle.len() != pad::DOODLE_W * pad::DOODLE_H {
            self.load_doodle();
        }
        let d = pad::DOODLE as i32;
        l.rect(0, 0, SW, l.h, true);
        for (i, s) in self.doodle.iter().enumerate() {
            if *s != 0 {
                let (cx, cy) = ((i % pad::DOODLE_W) as i32, (i / pad::DOODLE_W) as i32);
                l.rect(cx * d, cy * d, d, d, false);
            }
        }
        // Where a sharp picture is, on an Advance's screen.
        let (x, y, w, h) = (40, 27, 720, 480);
        l.rect(x, y, w, h, false);
        l.frame(x + 8, y + 8, w - 16, h - 16, 2);
        l.text_mid("Your game goes here.", x, w, y + 150, 4, true);
        l.text_mid(
            "Draw on the black edge with a finger.",
            x,
            w,
            y + 220,
            2,
            true,
        );
        super::widgets::keys(l, x, w, y + 300, &[("A", "WIPE"), ("B", "DONE")]);
    }
}
