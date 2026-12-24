//! Widgets drawn by hand: the board of guesses, the strip of letters tried, the bars of the
//! statistics.
//!
//! The marks are told apart by tone, as the panel has no colours: a black tile is a letter
//! in its place, a grey tile a letter of the word in another place, a white tile with a pale
//! letter one that is not in the word.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx, TextAlign, Widget};
use rosie_app::rosie_ui::Rect;

use crate::game::{Game, Mark, MAX_GUESSES};

const ZERO: Rect = Rect::new(0, 0, 0, 0);
/// Largest board tile and the room between tiles.
const TILE: u32 = 72;
const GAP: u32 = 8;
/// The grey of a letter that is in the word, somewhere else (a level of the panel).
const NEAR: u8 = LINE;

/// How a tile is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    Empty,
    /// A letter typed, not yet guessed.
    Typed,
    Marked(Mark),
}

/// A sans style `px` pixels tall.
fn sized_px(px: f32, weight: u16) -> TextStyle {
    TextStyle::new(Family::Sans, px * 72.0 / DPI, weight, 1.0)
}

/// One line of text in the middle of `r`.
fn text_mid(cx: &mut Ctx, c: &mut Canvas, s: &str, st: &TextStyle, r: Rect) {
    let (_, h) = cx.text.measure(s, st, None, Some(1));
    let y = r.y + (r.h as i32 - h as i32) / 2;
    cx.text.draw(
        c,
        s,
        st,
        Rect::new(r.x, y, r.w, h + h / 4),
        TextAlign::Center,
        Some(1),
    );
}

fn draw_tile(cx: &mut Ctx, c: &mut Canvas, r: Rect, letter: Option<char>, tile: Tile) {
    let rad = (r.w.min(r.h) as f32 / 8.0).min(RADIUS);
    let inner = Rect::new(
        r.x + 1,
        r.y + 1,
        r.w.saturating_sub(2),
        r.h.saturating_sub(2),
    );
    let ink = match tile {
        Tile::Empty => {
            c.stroke_rounded(inner, rad, 2.0, LINE);
            INK
        }
        Tile::Typed => {
            c.stroke_rounded(inner, rad, 3.0, INK);
            INK
        }
        Tile::Marked(Mark::Hit) => {
            c.fill_rounded(r, rad, INK);
            PAPER
        }
        Tile::Marked(Mark::Near) => {
            c.fill_rounded(r, rad, NEAR);
            c.stroke_rounded(inner, rad, 2.0, INK);
            INK
        }
        Tile::Marked(Mark::Miss) => {
            c.stroke_rounded(inner, rad, 2.0, LINE);
            INK_3
        }
    };
    if let Some(l) = letter {
        let st = sized_px(r.h as f32 * 0.56, 700).color(ink);
        text_mid(cx, c, &l.to_ascii_uppercase().to_string(), &st, r);
    }
}

// ---------------------------------------------------------------- board

/// Rows of tiles: the guesses with their marks, the letters being typed, empty rows.
pub struct Board {
    rows: Vec<Vec<(Option<char>, Tile)>>,
    len: usize,
    tile: u32,
    r: Rect,
}

/// The board of a round, with `entry` in the row of the next guess.
pub fn board(game: &Game, entry: &str) -> Board {
    let len = game.len();
    let mut rows: Vec<Vec<(Option<char>, Tile)>> = Vec::new();
    for (i, g) in game.guesses.iter().enumerate() {
        rows.push(
            g.chars()
                .zip(game.marks(i))
                .map(|(c, m)| (Some(c), Tile::Marked(m)))
                .collect(),
        );
    }
    if rows.len() < MAX_GUESSES {
        let mut typed: Vec<(Option<char>, Tile)> = entry
            .chars()
            .take(len)
            .map(|c| (Some(c), Tile::Typed))
            .collect();
        typed.resize(len, (None, Tile::Empty));
        rows.push(typed);
    }
    rows.resize(MAX_GUESSES, vec![(None, Tile::Empty); len]);
    Board {
        rows,
        len,
        tile: TILE,
        r: ZERO,
    }
}

/// Rows of marked words (the examples of "How to play").
pub fn tiles(words: &[(&str, &[Mark])]) -> Board {
    let rows: Vec<Vec<(Option<char>, Tile)>> = words
        .iter()
        .map(|(w, marks)| {
            w.chars()
                .zip(marks.iter())
                .map(|(c, m)| (Some(c), Tile::Marked(*m)))
                .collect()
        })
        .collect();
    let len = rows.iter().map(Vec::len).max().unwrap_or(1);
    Board {
        rows,
        len,
        tile: 60,
        r: ZERO,
    }
}

impl Board {
    /// Tile size in `w` by `h`, and the board's size with it.
    fn fit(&self, w: u32, h: u32) -> (u32, u32, u32) {
        let (cols, rows) = (self.len.max(1) as u32, self.rows.len().max(1) as u32);
        let by_w = w.saturating_sub((cols - 1) * GAP) / cols;
        let by_h = h.saturating_sub((rows - 1) * GAP) / rows;
        let t = self.tile.min(by_w).min(by_h).max(8);
        (t, cols * t + (cols - 1) * GAP, rows * t + (rows - 1) * GAP)
    }
}

impl<M> Widget<M> for Board {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        let (_, _, h) = self.fit(max_w, max_h);
        (max_w, h)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let (t, w, _) = self.fit(self.r.w, self.r.h);
        let x0 = self.r.x + (self.r.w as i32 - w as i32) / 2;
        for (j, row) in self.rows.iter().enumerate() {
            for (i, (letter, tile)) in row.iter().enumerate() {
                let r = Rect::new(
                    x0 + (i as u32 * (t + GAP)) as i32,
                    self.r.y + (j as u32 * (t + GAP)) as i32,
                    t,
                    t,
                );
                draw_tile(cx, c, r, *letter, *tile);
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

// ---------------------------------------------------------------- letters tried

const KEY_ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
const KEY_H: u32 = 38;
const KEY_GAP: u32 = 6;
/// Height of the strip of letters.
pub const STRIP_H: u32 = 3 * KEY_H + 2 * KEY_GAP;

/// The alphabet in the keyboard's order, each letter with the best mark it has had.
pub struct Strip {
    marks: [Option<Mark>; 26],
    r: Rect,
}

pub fn strip(game: &Game) -> Strip {
    Strip {
        marks: game.letters(),
        r: ZERO,
    }
}

impl<M> Widget<M> for Strip {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, STRIP_H)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let w = (self.r.w.saturating_sub(9 * KEY_GAP) / 10).min(60);
        for (j, keys) in KEY_ROWS.iter().enumerate() {
            let n = keys.len() as u32;
            let row_w = n * w + (n - 1) * KEY_GAP;
            let x0 = self.r.x + (self.r.w as i32 - row_w as i32) / 2;
            for (i, ch) in keys.chars().enumerate() {
                let r = Rect::new(
                    x0 + (i as u32 * (w + KEY_GAP)) as i32,
                    self.r.y + (j as u32 * (KEY_H + KEY_GAP)) as i32,
                    w,
                    KEY_H,
                );
                let inner = Rect::new(
                    r.x + 1,
                    r.y + 1,
                    r.w.saturating_sub(2),
                    r.h.saturating_sub(2),
                );
                let (ink, weight) = match self.marks[(ch as u8 - b'a') as usize] {
                    None => {
                        c.stroke_rounded(inner, 6.0, 1.5, INK_2);
                        (INK, 600)
                    }
                    Some(Mark::Hit) => {
                        c.fill_rounded(r, 6.0, INK);
                        (PAPER, 700)
                    }
                    Some(Mark::Near) => {
                        c.fill_rounded(r, 6.0, NEAR);
                        c.stroke_rounded(inner, 6.0, 1.5, INK);
                        (INK, 700)
                    }
                    // Ruled out: no box, a pale letter.
                    Some(Mark::Miss) => (LINE, 400),
                };
                text_mid(
                    cx,
                    c,
                    &ch.to_ascii_uppercase().to_string(),
                    &sized_px(KEY_H as f32 * 0.58, weight).color(ink),
                    r,
                );
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

// ---------------------------------------------------------------- statistics

const BAR_H: u32 = 40;
const BAR_GAP: u32 = 10;

/// How many rounds were won with 1, 2, ... guesses, as bars.
pub struct Bars {
    counts: [u32; MAX_GUESSES],
    r: Rect,
}

pub fn bars(counts: [u32; MAX_GUESSES]) -> Bars {
    Bars { counts, r: ZERO }
}

impl<M> Widget<M> for Bars {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        (
            max_w,
            MAX_GUESSES as u32 * BAR_H + (MAX_GUESSES as u32 - 1) * BAR_GAP,
        )
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let most = self.counts.iter().copied().max().unwrap_or(0).max(1);
        let (label_w, min_w) = (40u32, 56u32);
        let room = self.r.w.saturating_sub(label_w);
        for (i, n) in self.counts.iter().enumerate() {
            let y = self.r.y + (i as u32 * (BAR_H + BAR_GAP)) as i32;
            text_mid(
                cx,
                c,
                &(i + 1).to_string(),
                &TITLE,
                Rect::new(self.r.x, y, label_w - 12, BAR_H),
            );
            let w = min_w + (room.saturating_sub(min_w) as u64 * *n as u64 / most as u64) as u32;
            let bar = Rect::new(self.r.x + label_w as i32, y, w, BAR_H);
            let count = Rect::new(bar.x + w as i32 - min_w as i32, y, min_w, BAR_H);
            if *n == 0 {
                c.fill_rounded(bar, 6.0, FILL);
                text_mid(cx, c, "0", &LABEL.color(INK_2), count);
            } else {
                c.fill_rounded(bar, 6.0, INK);
                text_mid(
                    cx,
                    c,
                    &n.to_string(),
                    &LABEL.weight(700).color(PAPER),
                    count,
                );
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
}
