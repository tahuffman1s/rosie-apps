//! Widgets drawn by hand: the keypad, which shares out all the room it is given, and the
//! display, whose lines get smaller to fit a long expression.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::icons;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx, TextAlign, Widget};
use rosie_app::rosie_ui::Rect;
use rosie_app::Icon;

const ZERO: Rect = Rect::new(0, 0, 0, 0);

/// A sans style `px` pixels tall.
pub fn sized_px(px: f32, weight: u16) -> TextStyle {
    TextStyle::new(Family::Sans, px * 72.0 / DPI, weight, 1.0)
}

/// One line of text in the middle of `r`, aligned as asked.
fn text_mid(cx: &mut Ctx, c: &mut Canvas, s: &str, st: &TextStyle, r: Rect, align: TextAlign) {
    let (_, h) = cx.text.measure(s, st, None, Some(1));
    let y = r.y + (r.h as i32 - h as i32) / 2;
    cx.text
        .draw(c, s, st, Rect::new(r.x, y, r.w, h + h / 4), align, Some(1));
}

// ---------------------------------------------------------------- keypad

/// How a key looks. The panel has no colours: the kinds are told apart by tone and weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Digits and the point: white, outlined, large.
    Digit,
    /// + − × ÷ and the like: grey.
    Op,
    /// Functions and constants: white, outlined, smaller text.
    Func,
    /// C and ⌫: outlined in black.
    Edit,
    /// =: black.
    Equals,
}

pub struct PadKey<M> {
    pub label: &'static str,
    pub icon: Option<Icon>,
    pub kind: Kind,
    pub tap: M,
    pub long: Option<M>,
}

pub fn key<M>(label: &'static str, kind: Kind, tap: M) -> PadKey<M> {
    PadKey {
        label,
        icon: None,
        kind,
        tap,
        long: None,
    }
}

impl<M> PadKey<M> {
    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }
    pub fn on_long(mut self, m: M) -> Self {
        self.long = Some(m);
        self
    }
}

/// Keys in rows of `cols`, every key the same size, filling the rect it is laid out in.
pub struct Keypad<M> {
    cols: usize,
    gap: u32,
    keys: Vec<PadKey<M>>,
    rects: Vec<Rect>,
    r: Rect,
}

pub fn keypad<M>(cols: usize, keys: Vec<PadKey<M>>) -> Keypad<M> {
    Keypad {
        cols: cols.max(1),
        gap: 10,
        keys,
        rects: vec![],
        r: ZERO,
    }
}

impl<M> Keypad<M> {
    fn rows(&self) -> usize {
        self.keys.len().div_ceil(self.cols).max(1)
    }
}

/// Text size for a key of height `h`.
fn key_px(kind: Kind, h: u32, w: u32) -> f32 {
    let base = (h as f32).min(w as f32 * 0.8);
    match kind {
        Kind::Func => (base * 0.36).min(32.0),
        Kind::Edit => (base * 0.38).min(40.0),
        _ => (base * 0.46).min(54.0),
    }
}

impl<M: Clone> Widget<M> for Keypad<M> {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, max_h)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
        let (cols, rows, gap) = (self.cols as u32, self.rows() as u32, self.gap);
        let kw = r.w.saturating_sub((cols - 1) * gap) / cols;
        let kh = r.h.saturating_sub((rows - 1) * gap) / rows;
        // What is left over by the division goes to the outer margin, so the pad is centred.
        let x0 = r.x + (r.w - (cols * kw + (cols - 1) * gap)) as i32 / 2;
        self.rects = (0..self.keys.len() as u32)
            .map(|i| {
                let (col, row) = (i % cols, i / cols);
                Rect::new(
                    x0 + (col * (kw + gap)) as i32,
                    r.y + (row * (kh + gap)) as i32,
                    kw,
                    kh,
                )
            })
            .collect();
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        for (k, &r) in self.keys.iter().zip(&self.rects) {
            let inner = Rect::new(
                r.x + 1,
                r.y + 1,
                r.w.saturating_sub(2),
                r.h.saturating_sub(2),
            );
            let (ink, weight) = match k.kind {
                Kind::Digit => {
                    c.stroke_rounded(inner, RADIUS, 2.0, LINE);
                    (INK, 500)
                }
                Kind::Func => {
                    c.stroke_rounded(inner, RADIUS, 2.0, LINE);
                    (INK, 500)
                }
                Kind::Op => {
                    c.fill_rounded(r, RADIUS, FILL);
                    (INK, 600)
                }
                Kind::Edit => {
                    c.stroke_rounded(inner, RADIUS, 2.5, INK);
                    (INK, 600)
                }
                Kind::Equals => {
                    c.fill_rounded(r, RADIUS, INK);
                    (PAPER, 600)
                }
            };
            let px = key_px(k.kind, r.h, r.w);
            match k.icon {
                Some(i) => {
                    let s = (px * 1.1) as u32;
                    let ir = Rect::new(
                        r.x + (r.w as i32 - s as i32) / 2,
                        r.y + (r.h as i32 - s as i32) / 2,
                        s,
                        s,
                    );
                    icons::draw(c, i, ir, ink);
                }
                None => text_mid(
                    cx,
                    c,
                    k.label,
                    &sized_px(px, weight).color(ink),
                    r,
                    TextAlign::Center,
                ),
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        self.keys
            .iter()
            .zip(&self.rects)
            .find(|(_, r)| r.contains(x, y))
            .map(|(k, r)| (k.tap.clone(), *r))
    }
    fn long_press(&self, x: i32, y: i32) -> Option<M> {
        self.keys
            .iter()
            .zip(&self.rects)
            .find(|(_, r)| r.contains(x, y))
            .and_then(|(k, _)| k.long.clone())
    }
}

// ---------------------------------------------------------------- display

/// A line of the display: its text, the largest and smallest size it may take, weight, grey.
pub struct Line {
    pub text: String,
    pub px: f32,
    pub min_px: f32,
    pub weight: u16,
    pub grey: u8,
}

pub fn line(text: impl Into<String>, px: f32, min_px: f32, weight: u16, grey: u8) -> Line {
    Line {
        text: text.into(),
        px,
        min_px,
        weight,
        grey,
    }
}

/// Two lines set to the right, as on a desk calculator: the upper one in the top part, the
/// lower one at the bottom. Each line is made smaller until it fits; what still does not fit
/// loses its start (the end of an expression is what is being typed), shown by "…".
pub struct Display {
    upper: Line,
    lower: Line,
    r: Rect,
}

pub fn display(upper: Line, lower: Line) -> Display {
    Display {
        upper,
        lower,
        r: ZERO,
    }
}

/// The size `l` is drawn at within `w`, and its text (cut at the start when it must be).
fn fit(cx: &mut Ctx, l: &Line, w: u32) -> (TextStyle, String) {
    let mut px = l.px;
    loop {
        // A taller line box than the keys': ² and ⁻¹ reach above the capitals.
        let st = TextStyle::new(Family::Sans, px * 72.0 / DPI, l.weight, 1.3).color(l.grey);
        if cx.text.width(&l.text, &st) <= w {
            return (st, l.text.clone());
        }
        if px <= l.min_px {
            let chars: Vec<char> = l.text.chars().collect();
            for skip in 1..chars.len() {
                let s: String = std::iter::once('…')
                    .chain(chars[skip..].iter().copied())
                    .collect();
                if cx.text.width(&s, &st) <= w {
                    return (st, s);
                }
            }
            return (st, String::new());
        }
        px = (px * 0.9).max(l.min_px);
    }
}

impl<M> Widget<M> for Display {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, max_h)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let r = self.r;
        let w = r.w.saturating_sub(2 * MARGIN as u32);
        let x = r.x + MARGIN;
        let lower_h = (self.lower.px * 1.3) as u32;
        let upper_h = (self.upper.px * 1.3) as u32;
        let lower = Rect::new(x, r.bottom() - lower_h as i32 - M, w, lower_h);
        let upper = Rect::new(x, lower.y - upper_h as i32 - S, w, upper_h);
        for (l, lr) in [(&self.upper, upper), (&self.lower, lower)] {
            if l.text.is_empty() {
                continue;
            }
            let (st, text) = fit(cx, l, w);
            text_mid(cx, c, &text, &st, lr, TextAlign::Right);
        }
        // The line between the display and the keys.
        c.fill_rect(
            Rect::new(
                r.x + MARGIN,
                r.bottom() - 2,
                r.w.saturating_sub(2 * MARGIN as u32),
                2,
            ),
            LINE,
        );
    }
    fn rect(&self) -> Rect {
        self.r
    }
}
