//! Widgets drawn by hand: the board with its clues, and small pictures.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx, TextAlign, Widget};
use rosie_app::rosie_ui::Rect;

use crate::grid::{Board, Line, Mark, Picture};

const ZERO: Rect = Rect::new(0, 0, 0, 0);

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

/// Where a tap on the board landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Square(usize),
    Clue(Line),
}

/// The sizes of a board: a square, the room for the clues left of and above the squares.
pub const fn sizes(size: usize) -> (u32, u32) {
    if size <= 5 {
        (104, 130)
    } else {
        (58, 165)
    }
}

pub struct BoardView<M> {
    board: Board,
    /// Rows, then columns: the clue, and whether the black squares meet it.
    clues: Vec<(Line, Vec<u8>, bool)>,
    hint: Option<Line>,
    on_tap: fn(usize) -> M,
    on_long: fn(usize) -> M,
    on_clue: fn(Line) -> M,
    r: Rect,
}

pub fn board_view<M>(
    p: &Picture,
    b: &Board,
    hint: Option<Line>,
    on_tap: fn(usize) -> M,
    on_long: fn(usize) -> M,
    on_clue: fn(Line) -> M,
) -> BoardView<M> {
    let clues = Line::all(p.size)
        .map(|l| {
            let clue = p.clue(l);
            let met = b.meets(l, &clue);
            (l, clue, met)
        })
        .collect();
    BoardView {
        board: b.clone(),
        clues,
        hint,
        on_tap,
        on_long,
        on_clue,
        r: ZERO,
    }
}

impl<M> BoardView<M> {
    /// The top left corner of the first square.
    fn origin(&self) -> (i32, i32) {
        let (cell, clue) = sizes(self.board.size);
        let w = clue + cell * self.board.size as u32;
        (
            self.r.x + (self.r.w as i32 - w as i32) / 2 + clue as i32,
            self.r.y + clue as i32,
        )
    }

    fn rect_of(&self, spot: Spot) -> Rect {
        let (cell, clue) = sizes(self.board.size);
        let (x0, y0) = self.origin();
        let at = |i: usize| i as i32 * cell as i32;
        match spot {
            Spot::Square(i) => Rect::new(
                x0 + at(i % self.board.size),
                y0 + at(i / self.board.size),
                cell,
                cell,
            ),
            Spot::Clue(Line::Row(y)) => Rect::new(x0 - clue as i32, y0 + at(y), clue, cell),
            Spot::Clue(Line::Col(x)) => Rect::new(x0 + at(x), y0 - clue as i32, cell, clue),
        }
    }

    fn spot(&self, x: i32, y: i32) -> Option<Spot> {
        let (cell, clue) = sizes(self.board.size);
        let (x0, y0) = self.origin();
        let (cell, clue, n) = (cell as i32, clue as i32, self.board.size as i32);
        let (cx, cy) = ((x - x0).div_euclid(cell), (y - y0).div_euclid(cell));
        let (in_x, in_y) = ((0..n).contains(&cx), (0..n).contains(&cy));
        if in_x && in_y {
            Some(Spot::Square((cy * n + cx) as usize))
        } else if in_y && (x0 - clue..x0).contains(&x) {
            Some(Spot::Clue(Line::Row(cy as usize)))
        } else if in_x && (y0 - clue..y0).contains(&y) {
            Some(Spot::Clue(Line::Col(cx as usize)))
        } else {
            None
        }
    }

    fn draw_clue(&self, cx: &mut Ctx, c: &mut Canvas, line: Line, clue: &[u8], met: bool) {
        let r = self.rect_of(Spot::Clue(line));
        // The room of one number, packed towards the squares.
        let step = if self.board.size <= 5 { 40 } else { 31 };
        let px = if self.board.size <= 5 { 34.0 } else { 27.0 };
        let st = TextStyle::new(
            Family::Sans,
            px * 72.0 / DPI,
            if met { 400 } else { 700 },
            1.0,
        )
        .color(if met { INK_3 } else { INK });
        let numbers: &[u8] = if clue.is_empty() { &[0] } else { clue };
        for (k, n) in numbers.iter().rev().enumerate() {
            let off = 6 + (k as i32 + 1) * step;
            let nr = match line {
                Line::Row(_) => Rect::new(r.right() - off, r.y, step as u32, r.h),
                Line::Col(_) => Rect::new(r.x, r.bottom() - off, r.w, step as u32),
            };
            text_mid(cx, c, &n.to_string(), &st, nr);
        }
    }
}

impl<M> Widget<M> for BoardView<M> {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        let (cell, clue) = sizes(self.board.size);
        (max_w, clue + cell * self.board.size as u32 + 4)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let n = self.board.size;
        let (cell, clue) = sizes(n);
        let (x0, y0) = self.origin();
        let side = cell * n as u32;
        if let Some(l) = self.hint {
            let mut band = self.rect_of(Spot::Clue(l));
            match l {
                Line::Row(_) => band.w = clue + side,
                Line::Col(_) => band.h = clue + side,
            }
            c.fill_rect(band, FILL);
        }
        for (line, clue, met) in &self.clues {
            self.draw_clue(cx, c, *line, clue, *met);
        }
        // Thin lines first, so that the heavy ones are whole.
        for i in (0..=n).filter(|i| i % 5 != 0).chain((0..=n).step_by(5)) {
            let at = i as i32 * cell as i32;
            // The frame and the middle line are heavier: they are what one counts from.
            let (w, grey) = if i % 5 == 0 { (4, INK) } else { (2, INK_3) };
            let half = w as i32 / 2;
            c.fill_rect(Rect::new(x0 + at - half, y0 - 2, w, side + 4), grey);
            c.fill_rect(Rect::new(x0 - 2, y0 + at - half, side + 4, w), grey);
        }
        for (i, m) in self.board.marks.iter().enumerate() {
            let r = self.rect_of(Spot::Square(i));
            match m {
                Mark::None => {}
                Mark::Black => {
                    c.fill_rounded(Rect::new(r.x + 4, r.y + 4, r.w - 8, r.h - 8), 5.0, INK)
                }
                Mark::Cross => {
                    let (a, b) = (r.w as f32 * 0.36, r.w as f32 * 0.64);
                    let (x, y) = (r.x as f32, r.y as f32);
                    c.line(x + a, y + a, x + b, y + b, 3.0, INK_2);
                    c.line(x + a, y + b, x + b, y + a, 3.0, INK_2);
                }
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        let spot = self.spot(x, y)?;
        let msg = match spot {
            Spot::Square(i) => (self.on_tap)(i),
            Spot::Clue(l) => {
                // Only a clue that is met does something.
                self.clues
                    .iter()
                    .find(|(line, _, met)| *line == l && *met)?;
                (self.on_clue)(l)
            }
        };
        Some((msg, self.rect_of(spot)))
    }
    fn long_press(&self, x: i32, y: i32) -> Option<M> {
        match self.spot(x, y)? {
            Spot::Square(i) => Some((self.on_long)(i)),
            Spot::Clue(_) => None,
        }
    }
}

// ---------------------------------------------------------------- pictures

/// Black squares without a grid, as large as fits `side`.
pub struct Ink {
    size: usize,
    black: Vec<bool>,
    side: u32,
    grey: u8,
    r: Rect,
}

pub fn ink(p: &Picture, side: u32) -> Ink {
    Ink {
        size: p.size,
        black: p.black.clone(),
        side,
        grey: INK,
        r: ZERO,
    }
}

/// The black squares marked so far, paler: a puzzle in progress.
pub fn draft(b: &Board, side: u32) -> Ink {
    Ink {
        size: b.size,
        black: b.marks.iter().map(|m| *m == Mark::Black).collect(),
        side,
        grey: LINE,
        r: ZERO,
    }
}

impl<M> Widget<M> for Ink {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, self.side)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, _: &mut Ctx, c: &mut Canvas) {
        let cell = self.side.min(self.r.w).min(self.r.h) / self.size as u32;
        let side = cell * self.size as u32;
        let (x0, y0) = (
            self.r.x + (self.r.w as i32 - side as i32) / 2,
            self.r.y + (self.r.h as i32 - side as i32) / 2,
        );
        for (i, _) in self.black.iter().enumerate().filter(|(_, b)| **b) {
            let (x, y) = (i % self.size, i / self.size);
            c.fill_rect(
                Rect::new(
                    x0 + (x as u32 * cell) as i32,
                    y0 + (y as u32 * cell) as i32,
                    cell,
                    cell,
                ),
                self.grey,
            );
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

/// The frame of a picture in the gallery, with its number while there is nothing to show.
pub struct Frame {
    number: Option<usize>,
    side: u32,
    r: Rect,
}

pub fn frame(number: Option<usize>, side: u32) -> Frame {
    Frame {
        number,
        side,
        r: ZERO,
    }
}

impl<M> Widget<M> for Frame {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, self.side)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let x = self.r.x + (self.r.w as i32 - self.side as i32) / 2;
        let r = Rect::new(x, self.r.y, self.side, self.side);
        c.stroke_rounded(
            Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2),
            RADIUS,
            2.0,
            LINE,
        );
        if let Some(n) = self.number {
            text_mid(cx, c, &n.to_string(), &HEADLINE.color(INK_3), r);
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
}
