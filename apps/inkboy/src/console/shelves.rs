//! The shelf: the games as boxes on the shelves of a bookcase, one shelf for the
//! favourites, one for each console, and one for what comes with Inkboy. Under the box in
//! the middle is the moment its game was left at, and under that every box of the shelf
//! as a spine.

use super::options::Page;
use super::widgets::{dashed, fr, key, pat, ring, tri, LABELS};
use super::{fit, now_label, played_label, Act, Console, Go, Mode, Target};
use super::{MILESTONES, SLIDE_MS, SLIDE_STEPS, SLIDE_STEP_MS};
use crate::art::Art;
use crate::lcd::{self, Lcd, SW};
use crate::pad;
use crate::pixel;
use crate::shelf::{Game, Saves, Sort};
use rosie_app::rosie_ui::theme::PAPER;

/// What stands on a shelf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// A game: which one of the console's games.
    Game(usize),
    /// A box that turns the shelf to a game picked by chance.
    Lucky,
    /// The screenshots taken.
    Album,
    /// What has been played, as a card.
    Card,
}

/// One shelf of the bookcase.
pub struct Row {
    pub label: &'static str,
    pub items: Vec<Item>,
}

/// The orders the tabs above the shelf offer.
pub const SORTS: [(Sort, &str); 3] = [
    (Sort::Name, "A-Z"),
    (Sort::Recent, "RECENT"),
    (Sort::Played, "MOST PLAYED"),
];

/// A game not played for this long gathers a cobweb (s).
const DUSTY_S: i64 = 90 * 86_400;

/// A number of a name, the same each time: which label a game without art wears.
pub fn hash(key: &str) -> u32 {
    key.bytes().fold(0x811C_9DC5u32, |h, b| {
        (h ^ b as u32).wrapping_mul(0x0100_0193)
    })
}

fn initial(name: &str) -> char {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map_or('#', |c| c.to_ascii_uppercase())
}

/// "2 days ago", "just now".
fn ago(then: i64, now: i64) -> String {
    now_label(then, now).to_lowercase()
}

impl Console {
    /// The shelves, from the top: the favourites, each console's games, and Inkboy's own.
    pub(super) fn shelves(&self) -> Vec<Row> {
        let of = |f: &dyn Fn(&Game) -> bool| -> Vec<Item> {
            self.games
                .iter()
                .enumerate()
                .filter(|(_, g)| f(g))
                .map(|(i, _)| Item::Game(i))
                .collect()
        };
        let real = |g: &Game, look: pad::Look| g.path.is_some() && g.look() == look;
        let mut rows = vec![
            Row {
                label: "\u{2605} FAVOURITES",
                items: of(&|g| self.settings.favourites.contains(&g.key)),
            },
            Row {
                label: "GAME BOY",
                items: of(&|g| real(g, pad::Look::GameBoy)),
            },
            Row {
                label: "COLOR",
                items: of(&|g| real(g, pad::Look::Color)),
            },
            Row {
                label: "ADVANCE",
                items: of(&|g| real(g, pad::Look::Advance)),
            },
        ];
        let mut own = of(&|g| g.path.is_none());
        if self.games.iter().filter(|g| g.path.is_some()).count() > 1 {
            own.push(Item::Lucky);
        }
        own.extend([Item::Album, Item::Card]);
        rows.push(Row {
            label: "INKBOY",
            items: own,
        });
        rows.retain(|r| !r.items.is_empty());
        rows
    }

    /// The shelf stands at the game in the middle again, after the games moved: on the
    /// shelf it was on if the game is still there, else on its console's.
    pub(super) fn place(&mut self) {
        if let Item::Game(_) = self.item {
            self.item = Item::Game(self.at);
        }
        let rows = self.shelves();
        let has = |r: &Row| r.items.contains(&self.item);
        if rows.get(self.row).is_some_and(has) {
            return;
        }
        // (Its console's shelf rather than the favourites': the last that has it.)
        self.row = rows.iter().rposition(has).unwrap_or(0);
        if !rows.get(self.row).is_some_and(has) {
            self.item = rows
                .first()
                .and_then(|r| r.items.first().copied())
                .unwrap_or(Item::Card);
            self.row = 0;
        }
        if let Item::Game(i) = self.item {
            self.at = i;
        }
    }

    /// The game in the middle of the shelf, when it is a game that stands there.
    pub(super) fn middle(&self) -> Option<&Game> {
        match self.item {
            Item::Game(i) => self.games.get(i),
            _ => None,
        }
    }

    fn turn_to(&mut self, item: Item, dir: i32, now_ms: u64) {
        self.item = item;
        if let Item::Game(i) = item {
            self.at = i;
        }
        self.slide = Some((dir, now_ms));
    }

    /// The picture of the moment a game was left at, if it was ever played.
    fn moment(&mut self, key: &str) -> Option<Vec<u8>> {
        let data = &self.data;
        self.moments
            .entry(key.to_string())
            .or_insert_with(|| crate::shelf::read_shot(&Saves::new(data, key).auto_shot()))
            .clone()
    }

    /// What the player asked for on the shelf.
    pub(super) fn shelf_act(&mut self, act: Act, now_ms: u64) -> Go {
        let rows = self.shelves();
        let Some(row) = rows.get(self.row) else {
            return Go::Stay;
        };
        let n = row.items.len();
        let pos = row.items.iter().position(|i| *i == self.item).unwrap_or(0);
        // A direction held runs on: after a few boxes it goes a letter at a time.
        let dir = match act {
            Act::Left | Act::Prev => -1,
            Act::Right | Act::Next => 1,
            _ => 0,
        };
        self.run = match self.run {
            (d, k, t) if dir != 0 && d == dir && now_ms < t + 300 => (d, k + 1, now_ms),
            _ => (dir, 1, now_ms),
        };
        match act {
            Act::Left | Act::Prev | Act::Right | Act::Next if n > 1 => {
                let step = |p: usize| (p as i32 + dir).rem_euclid(n as i32) as usize;
                let mut to = step(pos);
                if self.run.1 > 4 && self.settings.sort == Sort::Name {
                    let letter = |p: usize| match row.items[p] {
                        Item::Game(i) => self.games.get(i).map(|g| initial(&g.name)),
                        _ => None,
                    };
                    let from = letter(pos);
                    let mut steps = 1;
                    while letter(to) == from && steps < n {
                        to = step(to);
                        steps += 1;
                    }
                }
                self.turn_to(row.items[to], dir, now_ms);
            }
            Act::Up | Act::Down if rows.len() > 1 => {
                let m = rows.len();
                self.row = if act == Act::Up {
                    (self.row + m - 1) % m
                } else {
                    (self.row + 1) % m
                };
                let to = &rows[self.row].items;
                // The same game where the shelf has it, else as far along.
                let item = if to.contains(&self.item) {
                    self.item
                } else {
                    to[pos.min(to.len() - 1)]
                };
                self.turn_to(item, 0, now_ms);
                self.slide = None;
            }
            Act::A | Act::Start => match self.item {
                Item::Game(_) => return self.open(now_ms),
                Item::Lucky => {
                    // Any game but the practice room, by the clocks' last digits.
                    let real: Vec<usize> = (0..self.games.len())
                        .filter(|i| self.games[*i].path.is_some())
                        .collect();
                    if let Some(n) = std::num::NonZeroU64::new(real.len() as u64) {
                        let mut r = (self.unix as u64 ^ now_ms.wrapping_mul(0x9E37_79B9)) | 1;
                        r ^= r << 13;
                        r ^= r >> 7;
                        r ^= r << 17;
                        self.at = real[(r % n) as usize];
                        self.item = Item::Game(self.at);
                        self.row = usize::MAX;
                        self.place();
                        self.slide = Some((1, now_ms));
                    }
                }
                Item::Album if self.album.is_empty() => {
                    self.note = Some("No pictures yet. The camera key takes one.".into());
                }
                Item::Album => self.go(Mode::Album(0)),
                Item::Card => self.go(Mode::Card),
            },
            Act::B if self.middle().is_some() => self.go(Mode::Info),
            Act::Fav if self.middle().is_some() => self.toggle_favourite(),
            Act::Fast => {
                let at = SORTS.iter().position(|s| s.0 == self.settings.sort);
                self.set_sort(SORTS[at.map_or(0, |i| (i + 1) % SORTS.len())].0);
            }
            Act::Select | Act::Menu => self.open_options(Page::Picture, ""),
            _ => {}
        }
        Go::Stay
    }

    pub(super) fn set_sort(&mut self, sort: Sort) {
        self.settings.sort = sort;
        self.order();
        self.save_settings();
    }

    /// The spine at `pos` of the shelf, touched.
    pub(super) fn jump(&mut self, pos: usize, now_ms: u64) {
        let rows = self.shelves();
        if let Some(item) = rows.get(self.row).and_then(|r| r.items.get(pos)) {
            let was = rows[self.row].items.iter().position(|i| *i == self.item);
            let dir = if was.is_some_and(|w| pos < w) { -1 } else { 1 };
            if was != Some(pos) {
                self.turn_to(*item, dir, now_ms);
            }
        }
    }

    /// The largest round number of hours a time played has reached.
    fn stamp(seconds: u64) -> Option<u64> {
        MILESTONES
            .iter()
            .rev()
            .find(|h| seconds >= **h * 3600)
            .copied()
    }

    /// A game's box: its art, or a label of its own (a pattern picked by its name) with
    /// the console it is for; and what its time on the shelf has left on it.
    pub(super) fn draw_box(&mut self, l: &mut Lcd, game: &Game, x: i32, y: i32, w: i32, h: i32) {
        match self.boxes.get(&game.key) {
            Some(Art::Cover(img)) => {
                let (iw, ih) = fit(img, w - 8, h - 8);
                let (ix, iy) = (x + (w - iw) / 2, y + h - ih - 4);
                l.image(img, ix, iy, iw, ih);
                l.frame(ix - 4, iy - 4, iw + 8, ih + 8, 4);
            }
            _ => {
                l.rect(x, y, w, h, false);
                l.frame(x, y, w, h, 4);
                // A band across the top with the console it is for.
                let band = h / 7;
                l.rect(x + 4, y + 4, w - 8, band, true);
                let word = match (&game.path, game.look()) {
                    (None, _) => "INKBOY",
                    (_, pad::Look::Advance) => "ADVANCE",
                    (_, pad::Look::Color) => "COLOR",
                    (_, pad::Look::GameBoy) => "GAME BOY",
                };
                let size = (band / 12).clamp(1, 4);
                if lcd::width(word, size) < w - 16 {
                    l.text_mid(word, x, w, y + 4 + (band - 7 * size) / 2, size, false);
                }
                // The label: its pattern, and the name on a plate along its foot, as big
                // as lets every word fit on a line.
                let (lx, ly, lw, lh) = (x + 14, y + band + 14, w - 28, h - band - 28);
                pat(l, lx, ly, lw, lh, (hash(&game.key) % LABELS as u32) as u8);
                l.frame(lx, ly, lw, lh, 3);
                let longest = game
                    .name
                    .split_whitespace()
                    .map(|w| w.chars().count())
                    .max()
                    .unwrap_or(1) as i32;
                let size = (1..=4)
                    .rev()
                    .find(|z| longest * 7 * z <= lw - 20)
                    .unwrap_or(1);
                let cols = ((lw - 16) / (7 * size)).max(1) as usize;
                let most = ((lh - 20) / (10 * size)).clamp(1, 3) as usize;
                let lines = lcd::wrap(&game.name, cols, most);
                let ph = lines.len() as i32 * 10 * size + 4 * size;
                l.rect(lx + 3, ly + lh - ph - 3, lw - 6, ph, false);
                l.rect(lx, ly + lh - ph - 6, lw, 3, true);
                for (i, text) in lines.iter().enumerate() {
                    let ty = ly + lh - ph + 2 * size - 2 + i as i32 * 10 * size;
                    l.text_mid(text, lx, lw, ty, size, true);
                }
            }
        }
        if game.path.is_none() || w < 150 {
            return;
        }
        let meta = self.meta(&game.key);
        if meta.last_played == 0 && meta.seconds == 0 {
            // Not played yet: a tag, as in the shop.
            l.rect(x - 8, y + h / 4, 84, 34, true);
            l.text("NEW", x + 6, y + h / 4 + 6, 3, false);
        } else if meta.last_played != 0 && self.unix - meta.last_played > DUSTY_S {
            // Long left alone: a cobweb in its corner.
            let (cx, cy) = (x + 4, y + 4);
            for k in 0..46 {
                for (dx, dy) in [
                    (k, 0),
                    (0, k),
                    (k * 3 / 4, k * 3 / 4),
                    (k, k / 3),
                    (k / 3, k),
                ] {
                    l.rect(cx + dx, cy + dy, 2, 2, false);
                }
            }
            for r in [18, 32, 46] {
                for k in 0..=r {
                    let yy = ((r * r - k * k) as f32).sqrt() as i32;
                    l.rect(cx + k * 2 / 3, cy + yy * 2 / 3, 2, 2, false);
                }
            }
        }
    }

    /// What stands on the shelf that is not a game.
    fn draw_extra(&mut self, l: &mut Lcd, item: Item, x: i32, y: i32, w: i32, h: i32) {
        let s = (w / 60).max(1);
        l.rect(x, y, w, h, false);
        match item {
            Item::Lucky => {
                dashed(l, x, y, w, h);
                l.text_mid("?", x, w, y + (h - 7 * 3 * s) / 2, 3 * s, true);
            }
            _ => {
                l.frame(x, y, w, h, 4);
                let band = h / 7;
                l.rect(x + 4, y + 4, w - 8, band, true);
                let (word, art): (&str, &[&str]) = if item == Item::Album {
                    ("ALBUM", &pixel::CART)
                } else {
                    ("PLAYER", &pixel::HERO)
                };
                let size = (band / 12).clamp(1, 4);
                l.text_mid(word, x, w, y + 4 + (band - 7 * size) / 2, size, false);
                let (sw, sh) = pixel::sprite_size(art, 2 * s);
                pixel::sprite(
                    &mut l.c,
                    art,
                    x + (w - sw) / 2,
                    y + band + (h - band - sh) / 2,
                    2 * s,
                );
            }
        }
    }

    pub(super) fn draw_shelf(&mut self, l: &mut Lcd, now_ms: u64) {
        l.clear();
        let rows = self.shelves();
        let row_at = self.row.min(rows.len().saturating_sub(1));
        let Some(row) = rows.get(row_at) else {
            return;
        };
        let items = row.items.clone();
        let n = items.len();
        let pos = items.iter().position(|i| *i == self.item).unwrap_or(0);
        // In the last week of the year it snows behind the boxes.
        let (_, month, day) = super::extras::civil(self.unix + self.utc_offset);
        if month == 12 && day >= 24 {
            for k in 0..44u32 {
                let h = k.wrapping_mul(0x9E37_79B9) >> 8;
                let (fx, fy) = ((h % 790) as i32, 56 + (h / 790 % 330) as i32);
                l.rect(fx + 3, fy, 3, 9, true);
                l.rect(fx, fy + 3, 9, 3, true);
            }
        }
        // The orders, as the dividers of a rack: a touch chooses one.
        let mut x = 24;
        for (sort, name) in SORTS {
            let w = lcd::width(name, 2) + 24;
            let on = self.settings.sort == sort;
            if on {
                l.rect(x, 12, w, 32, true);
            } else {
                fr(l, x, 12, w, 32, 3, true);
            }
            l.text(name, x + 12, 21, 2, !on);
            self.targets.push(((x, 0, w, 52), Target::Sort(sort)));
            x += w + 6;
        }
        let (up, down) = (
            rows[(row_at + rows.len() - 1) % rows.len()].label,
            rows[(row_at + 1) % rows.len()].label,
        );
        if rows.len() > 1 {
            // The shelf above.
            let w = lcd::width(up, 2);
            l.text(up, SW - 24 - w, 21, 2, true);
            tri(l, SW - 24 - w - 22, 20, 12, true, true);
            self.targets
                .push(((SW - 24 - w - 44, 0, w + 68, 52), Target::Act(Act::Up)));
        }
        let off = match self.slide {
            Some((dir, t)) if now_ms < t + SLIDE_MS => {
                // The step it is at: the first one at once.
                let step = ((now_ms - t) / SLIDE_STEP_MS + 1).min(SLIDE_STEPS);
                let f = step as f32 / SLIDE_STEPS as f32;
                dir as f32 * (1.0 - f) * (1.0 - f)
            }
            _ => 0.0,
        };
        // A game chosen goes down into the shelf, as a cartridge into its slot.
        let sink = match self.sinking {
            Some(t) => {
                let step = (now_ms.saturating_sub(t) / SLIDE_STEP_MS + 1).min(SLIDE_STEPS);
                step as f32 / SLIDE_STEPS as f32
            }
            None => 0.0,
        };
        // The shelf goes round: the last box is left of the first, so with two boxes the
        // other one stands on both sides.
        let sides: &[i32] = match n {
            1 => &[0],
            2..=4 => &[-1, 1, 0],
            _ => &[-2, 2, -1, 1, 0],
        };
        let (bw, bh, top) = (300.0f32, 332.0f32, 62.0f32);
        let floor = (top + bh) as i32 + 8;
        for &d in sides {
            let item = items[(pos as i32 + d).rem_euclid(n as i32) as usize];
            let p = d as f32 + off;
            let scale = 1.0 - 0.4 * p.abs().min(1.0);
            let (w, h) = ((bw * scale) as i32, (bh * scale) as i32);
            let cx = SW as f32 / 2.0 + p * 300.0;
            let x = (cx - w as f32 / 2.0).round() as i32;
            let mut y = (top + bh).round() as i32 - h;
            if d == 0 {
                y += (sink * bh) as i32;
            }
            match item {
                Item::Game(i) => {
                    let game = self.games[i].clone();
                    self.draw_box(l, &game, x, y, w, h);
                }
                item => self.draw_extra(l, item, x, y, w, h),
            }
            // Lighter the further from the middle.
            let target = if d != 0 {
                l.lighten(x, y, w, h);
                if d < 0 {
                    Act::Left
                } else {
                    Act::Right
                }
            } else {
                Act::A
            };
            self.targets.push(((x, y, w, h), Target::Act(target)));
            if d != 0 || off != 0.0 || sink != 0.0 {
                continue;
            }
            let Item::Game(i) = item else {
                continue;
            };
            let key = self.games[i].key.clone();
            // The middle one's star: black when it is a favourite; a tap marks it.
            let fav = self.settings.favourites.contains(&key);
            let (sx, sy, ss) = (x + w - 46, y - 14, 60);
            l.rect(sx, sy, ss, ss, true);
            l.rect(sx + 4, sy + 4, ss - 8, ss - 8, fav);
            l.text_mid("\u{2605}", sx, ss, sy + 16, 4, !fav);
            // (Before the box it stands on, which it overlaps.)
            self.targets.insert(
                0,
                ((sx - 10, sy - 10, ss + 20, ss + 20), Target::Act(Act::Fav)),
            );
            // The hours it has been played, as a stamp.
            let seconds = self.meta(&key).seconds;
            if let (true, Some(hours)) = (self.settings.milestones, Self::stamp(seconds)) {
                pixel::disc(&mut l.c, x + 2, y + h - 56, 46, 2, PAPER);
                ring(l, x + 2, y + h - 56, 42, &format!("{hours}H"), 3, false);
            }
        }
        // The shelf they stand on, and all under it.
        l.rect(0, floor, SW, l.h - floor, false);
        l.rect(0, floor, SW, 4, true);
        let count = match items.iter().filter(|i| matches!(i, Item::Game(_))).count() {
            _ if row.label == "INKBOY" => row.label.to_string(),
            1 => format!("{} \u{b7} 1 GAME", row.label),
            k => format!("{} \u{b7} {k} GAMES", row.label),
        };
        l.rect(0, floor + 4, lcd::width(&count, 2) + 40, 34, true);
        l.text(&count, 16, floor + 14, 2, false);
        if rows.len() > 1 {
            // The shelf below.
            let w = lcd::width(down, 2);
            l.text(down, SW - 24 - w, floor + 14, 2, true);
            tri(l, SW - 24 - w - 22, floor + 14, 12, false, true);
            self.targets.push((
                (SW - 24 - w - 44, floor + 4, w + 68, 40),
                Target::Act(Act::Down),
            ));
        }
        let none = !self.games.iter().any(|g| g.path.is_some());
        let (tx, ty) = (260, floor + 54);
        // What the box in the middle is: a picture of it, its name, and a word about it.
        let (name, chip, word, keys): (String, String, String, &[(&str, &str)]) = match self.item {
            Item::Game(i) => {
                let game = self.games[i].clone();
                let meta = self.meta(&game.key);
                let shot = self.moment(&game.key);
                let (px, py, pw, ph) = (44, ty, 180, 162);
                match &shot {
                    Some(shot) => {
                        // In its own shape: an Advance picture is wider.
                        let v = pad::View::for_len(shot.len());
                        let h = (pw as usize * v.h / v.w) as i32;
                        l.game(shot, px, py + (ph - h) / 2, pw, h);
                    }
                    None => {
                        l.text_mid("PRESS", px, pw, py + 54, 3, true);
                        l.text_mid("A", px, pw, py + 88, 3, true);
                    }
                }
                l.frame(px - 4, py - 4, pw + 8, ph + 8, 4);
                self.targets
                    .push(((px - 4, py - 4, pw + 8, ph + 8), Target::Act(Act::A)));
                let chip = match (&game.path, meta.seconds, meta.last_played) {
                    (_, 0, 0) => "NEW".to_string(),
                    (_, s, _) => format!("CONTINUE \u{b7} {}", played_label(s)),
                };
                let word = match (&game.path, meta.last_played) {
                    (None, 0) => "A room to try the buttons in".to_string(),
                    (_, 0) => "Not played yet".to_string(),
                    (_, t) => format!("Left off {}", ago(t, self.unix)),
                };
                (
                    game.name,
                    chip,
                    word,
                    &[("A", "PLAY"), ("B", "FLIP"), ("SELECT", "OPTIONS")],
                )
            }
            Item::Lucky => (
                "Lucky dip".into(),
                "ANY GAME".into(),
                "Picks a game for you".into(),
                &[("A", "DIP IN"), ("SELECT", "OPTIONS")],
            ),
            Item::Album => (
                "Album".into(),
                match self.album.len() {
                    1 => "1 PICTURE".into(),
                    k => format!("{k} PICTURES"),
                },
                "Taken with the camera key".into(),
                &[("A", "OPEN"), ("SELECT", "OPTIONS")],
            ),
            Item::Card => (
                "Player card".into(),
                played_label(self.total_s),
                "All you have played".into(),
                &[("A", "OPEN"), ("SELECT", "OPTIONS")],
            ),
        };
        if none && matches!(self.item, Item::Game(_)) {
            // No game yet: where they go, on a note.
            l.rect(tx + 8, ty + 4, 500, 150, true);
            l.rect(tx, ty - 4, 500, 150, false);
            l.frame(tx, ty - 4, 500, 150, 4);
            l.text_mid("Room on the shelf!", tx, 500, ty + 14, 3, true);
            l.text_mid("Copy .gb .gbc .gba files into", tx, 500, ty + 58, 2, true);
            l.text_mid("Books, then choose FIND GAMES", tx, 500, ty + 84, 2, true);
            l.text_mid(
                "in the options. A plays this one.",
                tx,
                500,
                ty + 110,
                2,
                true,
            );
        } else {
            let room = SW - tx - 24;
            let size = (3..=5)
                .rev()
                .find(|s| lcd::width(&name, *s) <= room)
                .unwrap_or(3);
            let name = lcd::cut(&name, (room / (7 * size)) as usize);
            l.text(&name, tx, ty + (5 - size) * 4, size, true);
            l.rect(tx, ty + 52, lcd::width(&chip, 3) + 28, 40, true);
            l.text(&chip, tx + 14, ty + 62, 3, false);
            l.text(&word, tx, ty + 108, 2, true);
            if !matches!(self.item, Item::Game(_)) {
                // (Where a game has its picture.)
                self.draw_extra(l, self.item, 74, ty, 120, 162);
            }
            // A touch on the name turns the box over.
            self.targets
                .push(((tx, ty - 6, room, 130), Target::Act(Act::B)));
            let mut kx = tx;
            for (k, v) in keys {
                kx = key(l, kx, ty + 138, k, v);
            }
        }
        // Every box of the shelf as a spine, the one in the middle tall and black.
        let base = l.h - 38;
        let most = 24usize;
        let first = pos.saturating_sub(most / 2).min(n.saturating_sub(most));
        let mut x = 44;
        let mut last = ' ';
        for (k, item) in items.iter().enumerate().skip(first).take(most) {
            let here = k == pos;
            let (name, h) = match item {
                Item::Game(i) => {
                    let g = &self.games[*i];
                    (g.name.clone(), 24 + (hash(&g.key) % 16) as i32)
                }
                _ => (String::new(), 30),
            };
            let (w, h) = if here { (30, 44) } else { (22, h) };
            if here {
                l.rect(x, base - h, w, h, true);
            } else {
                if let Item::Game(i) = item {
                    pat(
                        l,
                        x,
                        base - h,
                        w,
                        h,
                        (hash(&self.games[*i].key) % LABELS as u32) as u8,
                    );
                }
                fr(l, x, base - h, w, h + 3, 3, true);
            }
            let ch = initial(&name);
            if self.settings.sort == Sort::Name && !name.is_empty() && ch != last {
                l.text(&ch.to_string(), x + 4, base + 10, 2, true);
                last = ch;
            }
            self.targets
                .push(((x - 3, base - 60, w + 7, 98), Target::Jump(k)));
            x += w + 7;
        }
        l.rect(24, base, SW - 48, 4, true);
    }
}
