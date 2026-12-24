//! Inkboy's keyboard: a grid of letters at the bottom of the console's screen, as a game's
//! own name screen, worked with the direction pad and A or a finger. Whatever in Inkboy
//! needs words typed uses this one.
//!
//! Three pages of thirty: capitals, small letters, and figures with signs; under them the
//! keys to turn to each page, to rub out, and OK.

use crate::lcd::Lcd;

const PAGES: [&str; 3] = [
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ.-_@",
    "abcdefghijklmnopqrstuvwxyz.-_@",
    "1234567890!#$%&*+=?/:;~^()[]{}",
];
/// The keys under the letters: their label, first column and width in columns.
const BOTTOM: [(&str, usize, usize); 5] = [
    ("ABC", 0, 1),
    ("abc", 1, 1),
    ("123", 2, 1),
    ("DEL", 3, 3),
    ("OK", 6, 4),
];
/// The letters a row, and the rows (the last the keys under the letters).
const COLS: usize = 10;
const ROWS: i32 = 4;
/// How tall a key is at most (dots).
const KEY_H: i32 = 66;

/// What a key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Del,
    Ok,
}

/// Where a move goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keyboard {
    pub page: usize,
    /// The key chosen: a letter (0 to 29), or one under them (30 and on).
    pub at: usize,
}

impl Keyboard {
    /// Move the choice; `false` when it would leave the top of the keyboard (for what is
    /// above it to take).
    pub fn step(&mut self, d: Dir) -> bool {
        let letters = PAGES[0].len();
        let col_of = |k: usize| BOTTOM[k - letters].1;
        let key_at =
            |col: usize| letters + BOTTOM.iter().rposition(|(_, c, _)| *c <= col).unwrap_or(0);
        let last = letters + BOTTOM.len() - 1;
        let at = self.at;
        self.at = match d {
            Dir::Up if at >= letters => letters - COLS + col_of(at),
            Dir::Up if at < COLS => return false,
            Dir::Up => at - COLS,
            Dir::Down if at >= letters => at,
            Dir::Down if at >= letters - COLS => key_at(at % COLS),
            Dir::Down => at + COLS,
            Dir::Left if at >= letters => {
                if at == letters {
                    last
                } else {
                    at - 1
                }
            }
            Dir::Left => at / COLS * COLS + (at % COLS + COLS - 1) % COLS,
            Dir::Right if at >= letters => {
                if at == last {
                    letters
                } else {
                    at + 1
                }
            }
            Dir::Right => at / COLS * COLS + (at % COLS + 1) % COLS,
        };
        true
    }

    /// The chosen key pressed: what it types, if anything (the page keys turn the page).
    pub fn press(&mut self) -> Option<Key> {
        let letters = PAGES[0].len();
        match self.at {
            k if k < letters => PAGES[self.page].chars().nth(k).map(Key::Char),
            k if k < letters + 3 => {
                self.page = k - letters;
                None
            }
            k if k == letters + 3 => Some(Key::Del),
            _ => Some(Key::Ok),
        }
    }

    /// A key touched: chosen and pressed.
    pub fn tap(&mut self, k: usize) -> Option<Key> {
        self.at = k;
        self.press()
    }

    /// How tall it is on a screen `h` dots high, with `room` above it for other things.
    pub fn height(h: i32, room: i32) -> i32 {
        Self::key_h(h, room) * ROWS
    }

    fn key_h(h: i32, room: i32) -> i32 {
        ((h - room) / ROWS).clamp(40, KEY_H)
    }

    /// Drawn across `x`..`x + w`, its bottom at `bottom`, leaving `room` dots of the screen
    /// above it; where each key is (to touch), by number.
    pub fn draw(
        &self,
        l: &mut Lcd,
        x: i32,
        w: i32,
        bottom: i32,
        room: i32,
    ) -> Vec<((i32, i32, i32, i32), usize)> {
        let kw = (w - 24) / COLS as i32;
        let kh = Self::key_h(l.h, room);
        let top = bottom - kh * ROWS;
        let mut out = Vec::new();
        let mut key = |l: &mut Lcd,
                       col: usize,
                       row: i32,
                       cols: usize,
                       label: &str,
                       chosen: bool,
                       k: usize| {
            let (kx, ky) = (x + 12 + col as i32 * kw, top + row * kh);
            let (ww, hh) = (cols as i32 * kw - 6, kh - 6);
            l.rect(kx, ky, ww, hh, true);
            if !chosen {
                l.rect(kx + 2, ky + 2, ww - 4, hh - 4, false);
            }
            let size = if label.chars().count() > 1 || hh < 50 {
                3
            } else {
                4
            };
            l.text_mid(label, kx, ww, ky + (hh - 7 * size) / 2, size, !chosen);
            out.push(((kx, ky, ww + 6, hh + 6), k));
            (kx, ky, ww, hh)
        };
        for (i, c) in PAGES[self.page].chars().enumerate() {
            key(
                l,
                i % COLS,
                (i / COLS) as i32,
                1,
                &c.to_string(),
                self.at == i,
                i,
            );
        }
        let letters = PAGES[0].len();
        for (k, (label, col, cols)) in BOTTOM.iter().enumerate() {
            let chosen = self.at == letters + k;
            let (kx, ky, ww, hh) = key(l, *col, ROWS - 1, *cols, label, chosen, letters + k);
            if k == self.page {
                // The page shown: underlined.
                l.rect(kx + 8, ky + hh - 10, ww - 16, 3, !chosen);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_chosen_and_pressed() {
        let mut k = Keyboard::default();
        assert_eq!(k.press(), Some(Key::Char('A')));
        assert!(k.step(Dir::Down) && k.step(Dir::Right));
        assert_eq!(k.press(), Some(Key::Char('L')));
        assert!(k.step(Dir::Left) && k.step(Dir::Left));
        assert_eq!(k.press(), Some(Key::Char('T')), "round the row");
        // Down to the keys under the letters, to the small letters' page.
        k.step(Dir::Down);
        k.step(Dir::Down);
        assert_eq!(k.at, 34, "under the last columns, OK");
        assert_eq!(k.press(), Some(Key::Ok));
        assert_eq!(k.tap(31), None);
        assert_eq!(k.tap(0), Some(Key::Char('a')));
        assert_eq!(k.tap(33), Some(Key::Del));
        k.at = 4;
        assert!(!k.step(Dir::Up), "off the top");
        k.at = 33;
        k.step(Dir::Up);
        assert_eq!(k.at, 23);
    }
}
