//! What a player made, drawn as things kept: the saves as pictures pinned up, the rewind
//! as a cassette, the achievements as a sheet of stickers, and what is known of a game on
//! the back of its box.

use super::widgets::{dashed, dotted_ring, fr, key, keys, ring};
use super::{now_label, played_label, size_label, Act, Console, Target, MILESTONES};
use crate::lcd::{self, Lcd, SH, SW};
use crate::meta;
use crate::pad;
use crate::pixel;
use crate::play::{FRAME_US, REWIND_FRAMES};
use crate::shelf::SLOTS;
use rosie_app::rosie_ui::theme::{INK, PAPER};

/// A padlock, its top left at `x, y`.
fn padlock(l: &mut Lcd, x: i32, y: i32) {
    fr(l, x + 5, y, 20, 22, 4, true);
    l.rect(x, y + 14, 30, 24, true);
    l.rect(x + 13, y + 22, 4, 8, false);
}

impl Console {
    /// How many stickers a page of the achievements holds: rows of four.
    pub(super) fn cheevo_page(&self) -> usize {
        if pad::game_area(self.front_look()).h as i32 >= SH {
            12
        } else {
            8
        }
    }

    /// The save files as pictures pinned up side by side: the chosen one in a thick
    /// frame, a locked one with a padlock.
    pub(super) fn draw_slots(&mut self, l: &mut Lcd, save: bool) {
        self.behind(l);
        l.window(16, 8, SW - 32, l.h - 16);
        let tall = l.h >= SH;
        let title = if save { "SAVE" } else { "LOAD" };
        if tall {
            l.text_mid(title, 16, SW - 32, 40, 5, true);
        } else {
            l.text_mid(title, 16, SW - 32, 30, 4, true);
        }
        let meta = self
            .session
            .as_ref()
            .map(|s| s.meta.clone())
            .unwrap_or_default();
        let (top, ch) = if tall { (170, 330) } else { (82, 300) };
        for n in 0..SLOTS {
            // (Pinned up a little askew, where there is room.)
            let dy = if tall { [0, -24, 10][n % 3] } else { 0 };
            let (x, y) = (48 + n as i32 * 240, top + dy);
            l.rect(x + 8, y + 8, 224, ch, true);
            l.rect(x, y, 224, ch, false);
            l.frame(x, y, 224, ch, if n == self.cursor { 8 } else { 3 });
            let (px, py, pw, ph) = (x + 22, y + 26, 180, 162);
            match self.slot_shots.get(n).and_then(|s| s.as_ref()) {
                Some(shot) => {
                    let v = pad::View::for_len(shot.len());
                    let h = (pw as usize * v.h / v.w) as i32;
                    let y = py + (ph - h) / 2;
                    l.game(shot, px, y, pw, h);
                    l.frame(px - 4, y - 4, pw + 8, h + 8, 4);
                }
                None => dashed(l, px, py, pw, ph),
            }
            l.text(&format!("File {}", n + 1), px, y + 210, 4, true);
            let when = match meta.slots[n] {
                Some(t) => {
                    let w = now_label(t, self.unix).to_lowercase();
                    format!("{}{}", w[..1].to_uppercase(), &w[1..])
                }
                None => "Empty".into(),
            };
            l.text(&when, px, y + 258, 2, true);
            if meta.locked[n] {
                padlock(l, x + 172, y + 204);
            }
            // The pin.
            pixel::disc(&mut l.c, x + 112, y + 4, 12, 2, INK);
            pixel::disc(&mut l.c, x + 109, y + 1, 4, 2, PAPER);
            self.targets.push(((x, y, 224, ch), Target::Row(n)));
        }
        let what = if save { "SAVE HERE" } else { "LOAD" };
        keys(
            l,
            16,
            SW - 32,
            l.h - 56,
            &[("A", what), ("SELECT", "LOCK"), ("B", "BACK")],
        );
    }

    /// The rewind as a cassette under the moment shown: its reels trade tape as it goes
    /// back, its counter says how far, and under it the tape itself to put a finger on.
    pub(super) fn draw_rewind(&mut self, l: &mut Lcd, i: usize, now_ms: u64) {
        let Some(s) = self.session.as_ref() else {
            return;
        };
        let n = s.rewind.len();
        match s.rewind.get(i) {
            Some(m) => l.game(&m.grey, 0, 0, SW, l.h),
            None => l.game(&self.paused, 0, 0, SW, l.h),
        }
        let (top, (bx, bw)) = (l.h - 204, (60, SW - 120));
        if now_ms < self.scrub + super::SCRUB_MS {
            super::rewind_effect(l, top, now_ms / super::SCRUB_STEP_MS);
        }
        l.window(0, top, SW, 204);
        l.rect(40, top + 22, SW - 80, 108, true);
        l.rect(48, top + 30, SW - 96, 92, false);
        // How much of the tape is behind the moment shown.
        let last = n.saturating_sub(1);
        let at = i.min(last);
        let done = if last == 0 {
            1.0
        } else {
            at as f32 / last as f32
        };
        for (cx, part) in [(170, done), (630, 1.0 - done)] {
            let cy = top + 76;
            pixel::disc(&mut l.c, cx, cy, 22 + (22.0 * part) as i32, 2, INK);
            pixel::disc(&mut l.c, cx, cy, 16, 2, PAPER);
            pixel::disc(&mut l.c, cx, cy, 12, 2, INK);
            l.rect(cx - 2, cy - 14, 4, 28, false);
            l.rect(cx - 14, cy - 2, 28, 4, false);
        }
        // Pictures of the game to seconds (59.73 a second).
        let back = (last - at) as u64 * REWIND_FRAMES as u64;
        let secs = back * FRAME_US / 1_000_000;
        let label = if secs == 0 {
            "NOW".to_string()
        } else {
            format!("-{}:{:02}", secs / 60, secs % 60)
        };
        l.rect(300, top + 42, 200, 68, true);
        l.rect(306, top + 48, 188, 56, false);
        l.text_mid(&label, 300, 200, top + 58, 5, true);
        l.rect(bx, top + 148, bw, 6, true);
        let x = if n > 1 {
            bx + (at * bw as usize / (n - 1)) as i32
        } else {
            bx + bw
        };
        l.rect(x - 10, top + 136, 20, 30, true);
        l.rect(x - 5, top + 141, 10, 20, false);
        l.text("\u{25c0}\u{25c0} REWIND", 60, top + 174, 2, true);
        let kx = key(l, 372, top + 168, "A", "PLAY FROM HERE");
        key(l, kx, top + 168, "B", "CANCEL");
        self.targets.push(((0, top, SW, 204), Target::Bar));
    }

    /// The game's achievements as a sheet of stickers: the earned ones stuck on, a ring of
    /// dots where each of the others will go, and under them what the chosen one is.
    pub(super) fn draw_cheevos(&mut self, l: &mut Lcd) {
        self.behind(l);
        let (x, w) = (16, SW - 32);
        l.window(x, 8, w, l.h - 16);
        let set = self.ra_set.clone();
        let title = set
            .as_ref()
            .filter(|s| !s.title.is_empty())
            .map_or("ACHIEVEMENTS".to_string(), |s| s.title.clone());
        l.text_mid(&lcd::cut(&title, 26), x, w, 26, 4, true);
        let cheat = self.session.as_ref().is_some_and(|s| s.cheats_on() > 0);
        let status = match (&self.ra, &self.ra_note, &set) {
            (None, _, _) => Some("Sign in under OPTIONS, CONSOLE.".to_string()),
            (_, Some(n), _) => Some(n.clone()),
            (_, _, None) => Some("Looking for achievements...".to_string()),
            (_, _, Some(s)) if s.achievements.is_empty() => Some("None for this game.".to_string()),
            _ => None,
        };
        if let Some(st) = status {
            for (i, line) in lcd::wrap(&st, 24, 3).iter().enumerate() {
                l.text_mid(line, x, w, (l.h - 60) / 2 + i as i32 * 40, 4, true);
            }
            return;
        }
        let set = set.unwrap_or_default();
        let (n, pts) = set.earned();
        let sub = if cheat {
            "PAUSED: A CHEAT IS ON".to_string()
        } else {
            format!(
                "\u{2605} {n}/{} \u{b7} {pts}/{} POINTS",
                set.achievements.len(),
                set.points()
            )
        };
        l.text_mid(&sub, x, w, 70, 2, true);
        l.rect(x + 24, 98, w - 48, 3, true);
        let page = self.cheevo_page();
        let first = self.cursor / page * page;
        let cell = if l.h >= SH { 150 } else { 140 };
        let r = cell / 2 - 16;
        for (k, a) in set.achievements.iter().enumerate().skip(first).take(page) {
            let at = (k - first) as i32;
            let (cx, cy) = (130 + (at % 4) * 180, 112 + cell / 2 + (at / 4) * cell);
            if a.earned {
                pixel::disc(&mut l.c, cx + 5, cy + 5, r + 6, 2, INK);
                pixel::disc(&mut l.c, cx, cy, r + 6, 2, INK);
                pixel::disc(&mut l.c, cx, cy, r, 2, PAPER);
                let side = (r as f32 * 1.36) as i32;
                match self.badges.get(&a.badge) {
                    Some(img) => l.image(img, cx - side / 2, cy - side / 2, side, side),
                    None => l.text_mid("\u{2605}", cx - 30, 60, cy - 21, 6, true),
                }
            } else {
                dotted_ring(l, cx, cy, r + 2);
                l.text_mid("?", cx - 20, 40, cy - 14, 4, true);
            }
            if k == self.cursor {
                fr(
                    l,
                    cx - cell / 2 + 2,
                    cy - cell / 2 + 2,
                    cell - 4,
                    cell - 4,
                    5,
                    true,
                );
            }
            self.targets
                .push(((cx - 90, cy - cell / 2, 180, cell), Target::Row(k)));
        }
        let foot = 112 + cell * (page as i32 / 4);
        l.rect(x + 24, foot + 6, w - 48, 3, true);
        if let Some(a) = set.achievements.get(self.cursor) {
            let mark = if a.earned { "\u{2605} " } else { "" };
            let head = format!("{mark}{} \u{b7} +{}", lcd::cut(&a.title, 24), a.points);
            l.text(&head, x + 40, foot + 26, 3, true);
            for (i, line) in lcd::wrap(&a.description, 48, 2).iter().enumerate() {
                l.text(line, x + 40, foot + 62 + i as i32 * 22, 2, true);
            }
        }
        let pages = set.achievements.len().div_ceil(page);
        if pages > 1 {
            let label = format!("{}/{pages}", first / page + 1);
            l.text(
                &label,
                x + w - 40 - lcd::width(&label, 2),
                foot + 30,
                2,
                true,
            );
        }
    }

    /// What is known about the game in the middle of the shelf, on the back of its box:
    /// its moment as the picture, what the database says as the words, its checksum as
    /// the bar code, and the hours played as stamps.
    pub(super) fn draw_info(&mut self, l: &mut Lcd, now_ms: u64) {
        self.draw_shelf(l, now_ms);
        l.fade();
        self.targets.clear();
        let Some(game) = self.games.get(self.at).cloned() else {
            return;
        };
        let (facts, found) = self.infos.get(&game.key).cloned().unwrap_or((None, None));
        let played = self.meta(&game.key);
        let (x, y, w, h) = (140, 14, 520, l.h - 74);
        l.rect(x + 10, y + 10, w, h, true);
        l.rect(x, y, w, h, false);
        l.frame(x, y, w, h, 5);
        l.rect(x + 5, y + 5, w - 10, 62, true);
        let title = match &found {
            Some(meta::Lookup::Found(d)) if !d.name.is_empty() => {
                // (Without the places in brackets, which are told below.)
                d.name
                    .split('(')
                    .next()
                    .unwrap_or(&d.name)
                    .trim()
                    .to_string()
            }
            _ => game.name.clone(),
        };
        let size = if lcd::width(&title, 4) <= w - 40 {
            4
        } else {
            3
        };
        let title = lcd::cut(&title, ((w - 40) / (7 * size)) as usize);
        l.text_mid(&title, x, w, y + 36 - 7 * size / 2, size, false);
        // Its picture: the moment it was left at.
        let (px, py, pw, ph) = (x + 30, y + 96, 220, 198);
        let shot =
            crate::shelf::read_shot(&crate::shelf::Saves::new(&self.data, &game.key).auto_shot());
        match &shot {
            Some(shot) => {
                let v = pad::View::for_len(shot.len());
                let sh = (pw as usize * v.h / v.w) as i32;
                let sy = py + (ph - sh) / 2;
                l.game(shot, px, sy, pw, sh);
                l.frame(px - 4, sy - 4, pw + 8, sh + 8, 4);
            }
            None => {
                dashed(l, px, py, pw, ph);
                l.text_mid("NOT PLAYED", px, pw, py + 80, 2, true);
                l.text_mid("YET", px, pw, py + 106, 2, true);
            }
        }
        // Beside it, what kind of game it is.
        let console = match (&game.path, game.look()) {
            (None, _) => "Inkboy",
            (_, pad::Look::Advance) => "Advance",
            (_, pad::Look::Color) => "Color",
            (_, pad::Look::GameBoy) => "Game Boy",
        };
        let mut side: Vec<String> = Vec::new();
        if let Some(meta::Lookup::Found(d)) = &found {
            side.extend(lcd::wrap(&d.genre.replace('-', "- "), 14, 2));
            if !d.players.is_empty() {
                let one = d.players.trim() == "1";
                side.push(format!(
                    "{} {}",
                    d.players,
                    if one { "player" } else { "players" }
                ));
            }
            side.push(d.year.clone());
            side.extend(lcd::wrap(&d.region(), 14, 2));
        }
        side.push(console.to_string());
        let mut sy = y + 100;
        for line in side.iter().filter(|s| !s.is_empty()).take(7) {
            let size = if line.chars().count() <= 10 { 3 } else { 2 };
            l.text(line, x + 280, sy, size, true);
            sy += 12 * size;
        }
        pixel::dotted(&mut l.c, x + 26, y + 322, w - 52, 4, INK);
        // Under them, who made it and how the player has got on with it.
        let mut lines: Vec<String> = Vec::new();
        match &found {
            Some(meta::Lookup::Found(d)) => {
                if !d.developer.is_empty() {
                    lines.push(format!("Made by {}.", d.developer));
                }
                if !d.publisher.is_empty() {
                    lines.push(format!("Published by {}.", d.publisher));
                }
            }
            Some(meta::Lookup::NotFound) => lines.push("Not in the database.".into()),
            Some(meta::Lookup::Offline) => lines.push("Offline: no more is known.".into()),
            None => lines.push("Looking it up...".into()),
        }
        lines.push(String::new());
        lines.push(match (played.seconds, played.last_played) {
            (0, 0) => "You: not played yet.".into(),
            (s, 0) => format!("You: {}.", played_label(s)),
            (s, last) => format!(
                "You: {}, {}.",
                played_label(s),
                now_label(last, self.unix).to_lowercase()
            ),
        });
        if let Some(f) = &facts {
            lines.push(format!("{} \u{b7} {}", f.file, size_label(f.bytes)));
        }
        for (i, line) in lines.iter().take(5).enumerate() {
            l.text(
                &lcd::cut(line, 32),
                x + 30,
                y + 346 + i as i32 * 30,
                2,
                true,
            );
        }
        // Its checksum as a bar code, the digits under it.
        if let Some(f) = &facts {
            let (mut bx, by) = (x + 30, y + h - 122);
            l.rect(bx, by, 4, 84, true);
            bx += 8;
            for i in 0..32 {
                let wide = f.crc >> (31 - i) & 1 == 1;
                if i % 2 == 0 {
                    l.rect(bx, by, if wide { 8 } else { 3 }, 70, true);
                }
                bx += if wide { 8 } else { 3 } + 2;
            }
            l.rect(bx, by, 4, 84, true);
            l.text(&format!("{:08X}", f.crc), x + 60, by + 76, 2, true);
        }
        // The hours played, as stamps: the last one reached, and the one before it.
        let reached: Vec<u64> = MILESTONES
            .iter()
            .copied()
            .filter(|hours| played.seconds >= hours * 3600)
            .collect();
        if let Some(hours) = reached.last() {
            ring(
                l,
                x + w - 80,
                y + h - 86,
                50,
                &format!("{hours}H"),
                4,
                false,
            );
        }
        if let Some(hours) = reached.iter().rev().nth(1) {
            ring(
                l,
                x + w - 178,
                y + h - 76,
                36,
                &format!("{hours}H"),
                3,
                true,
            );
        }
        keys(l, 0, SW, l.h - 42, &[("B", "FLIP BACK"), ("A", "PLAY")]);
        // Its picture starts it; anywhere else turns it back.
        self.targets.push(((px, py, pw, ph), Target::Act(Act::A)));
        self.targets.push(((0, 0, SW, SH), Target::Act(Act::B)));
    }
}
