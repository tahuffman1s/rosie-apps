//! The game's own window, laid out for the reader held upright: the menu bar (Game, Options,
//! Help), the side panel with the title, the score and the messages (beside the table on the
//! PC, above it here), the table, and the dialogs. Beside the table is the column a hand
//! reaches: the bumps and the plunger, which goes where the finger pulls it.
//!
//! The top of the screen is Rosie's: a tap on its first 40 dots, or a swipe down from there,
//! opens her quick settings over any app. So nothing to touch is up there, only a sky.

use rosie_app::rosie_ui::canvas::{quantize16, Canvas};
use rosie_app::rosie_ui::icons::{self, Icon};
use rosie_app::rosie_ui::text::{Align, Text};
use rosie_app::rosie_ui::theme::{
    Family, TextStyle, BODY, CAPTION, DISPLAY, FILL, HEADLINE, INK, INK_2, INK_3, LABEL, LINE,
    PAPER, STATUS_H,
};
use rosie_app::rosie_ui::Rect;

use crate::data::{Kind, Settings, Table};
use crate::dots::{luma, PH, PW};
use crate::engine::{Box4, Input, Layout, Score, State, PLACES};

pub const SW: i32 = 825;
pub const SH: i32 = 1200;
/// The strip kept for Rosie's quick settings: shown, never touched.
pub const SKY: Rect = Rect::new(0, 0, SW as u32, STATUS_H);
pub const BAR: Rect = Rect::new(0, SKY.h as i32, SW as u32, 64);
/// The side panel's place, above the table.
pub const SIDE: Rect = Rect::new(0, 108, SW as u32, 256);
pub const TABLE: Rect = Rect::new(0, SH - PH as i32, PW as u32, PH as u32);
const COLUMN: i32 = TABLE.x + PW as i32 + 4;
const COLUMN_W: u32 = (SW - COLUMN - 2) as u32;
/// How far down the dialog for a new high score may reach: Rosie's keyboard is below.
pub const ABOVE_KEYBOARD: i32 = SH - rosie_app::rosie_ui::widget::KEYBOARD_H as i32;

const PLUNGER: Rect = Rect::new(COLUMN, TABLE.y + 312, COLUMN_W, PH as u32 - 316);
/// The middle of the plunger's knob at rest, and pulled all the way.
pub const KNOB_REST: i32 = PLUNGER.y + 92;
pub const KNOB_FULL: i32 = KNOB_REST + 300;
/// The plunger is drawn in this many steps from rest to full.
pub const KNOB_STEPS: u8 = 20;

/// How far (0 to 1) a finger at `y` pulls the plunger: the knob is where the finger is.
pub fn pull_at(y: i32) -> f32 {
    ((y - KNOB_REST) as f32 / (KNOB_FULL - KNOB_REST) as f32).clamp(0.0, 1.0)
}

/// The step the plunger is drawn at when it is pulled this far.
pub fn knob(pull: f32) -> u8 {
    (pull.clamp(0.0, 1.0) * KNOB_STEPS as f32).round() as u8
}

/// A button of the column.
pub fn button(i: Input) -> Option<Rect> {
    let bump = |k: i32| Rect::new(COLUMN, TABLE.y + 4 + k * 100, COLUMN_W, 92);
    Some(match i {
        Input::BumpRight => bump(0),
        Input::BumpUp => bump(1),
        Input::BumpLeft => bump(2),
        Input::Plunger => PLUNGER,
        Input::Left | Input::Right => return None,
    })
}

/// What a finger at a place of the table or its column does.
pub fn hit(x: i32, y: i32) -> Option<Input> {
    if TABLE.contains(x, y) {
        return Some(if x < TABLE.x + PW as i32 / 2 {
            Input::Left
        } else {
            Input::Right
        });
    }
    Input::ALL
        .into_iter()
        .find(|i| button(*i).is_some_and(|r| r.contains(x, y)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Game,
    Options,
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Open(Menu),
    Close,
    NewGame,
    Launch,
    Pause,
    Scores,
    ClearScores,
    Demo,
    Exit,
    Players(u8),
    Table(Kind),
    Light,
    Clean,
    Controls,
    Topics,
    About,
    LookAgain,
}

/// What stands over the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Over {
    Menu(Menu),
    /// The high scores; `new`: the place just won; `edit`: the name being typed there.
    Scores {
        new: Option<usize>,
        edit: Option<String>,
    },
    Controls,
    Topics,
    About,
    /// The game stands still until it is touched.
    Paused,
    /// No game to play, and why.
    NoData(String),
}

/// What the menus and dialogs show.
pub struct Shown<'a> {
    pub settings: &'a Settings,
    pub tables: &'a [Table],
    pub kind: Option<Kind>,
    pub state: State,
    pub scores: &'a [Score],
}

pub type Hits = Vec<(Rect, Act)>;

const MENU_ITEM: TextStyle = BODY;

/// Stars in `r`, always the same ones for a place: what is drawn again does not twinkle.
pub fn stars(c: &mut Canvas, r: Rect) {
    const CELL: i32 = 34;
    for gy in r.y.div_euclid(CELL)..=(r.bottom() - 1).div_euclid(CELL) {
        for gx in r.x.div_euclid(CELL)..=(r.right() - 1).div_euclid(CELL) {
            let mut n =
                (gx as u32).wrapping_mul(0x9E37_79B1) ^ (gy as u32).wrapping_mul(0x85EB_CA77);
            n = (n ^ n >> 15).wrapping_mul(0x2C1B_3C6D);
            n ^= n >> 13;
            let (x, y) = (
                gx * CELL + (n & 31) as i32,
                gy * CELL + (n >> 5 & 31) as i32,
            );
            let big = n >> 10 & 15 == 0;
            // Room for the rays of a large one.
            let edge = if big { 6 } else { 2 };
            let inside =
                x - edge >= r.x && x + edge < r.right() && y - edge >= r.y && y + edge < r.bottom();
            if !inside || n >> 14 & 3 == 0 {
                continue;
            }
            if big {
                c.fill_rect(Rect::new(x - 5, y, 11, 1), PAPER);
                c.fill_rect(Rect::new(x, y - 5, 1, 11), PAPER);
                c.fill_rect(Rect::new(x - 1, y - 1, 3, 3), PAPER);
            } else {
                let size = 1 + (n >> 16 & 1);
                c.fill_rect(
                    Rect::new(x, y, size, size),
                    if n >> 17 & 1 == 0 { PAPER } else { LINE },
                );
            }
        }
    }
}

/// The planet of the icon, with its ring; `r` is its radius, the ring reaches twice as far.
fn planet(c: &mut Canvas, x: f32, y: f32, r: f32, ink: u8, paper: u8) {
    let ring = |a: f32| {
        let (sin, cos) = a.sin_cos();
        let (u, v) = (cos * r * 1.95, sin * r * 0.5);
        // Tilted by 20 degrees.
        (x + u * 0.94 + v * 0.34, y - u * 0.34 + v * 0.94)
    };
    let half = |c: &mut Canvas, from: f32, width: f32, grey: u8| {
        for k in 0..24 {
            let step = std::f32::consts::PI / 24.0;
            let (a, b) = (
                ring(from + k as f32 * step),
                ring(from + (k + 1) as f32 * step),
            );
            c.line(a.0, a.1, b.0, b.1, width, grey);
        }
    };
    let w = (r / 8.0).max(2.0);
    half(c, std::f32::consts::PI, w, ink);
    c.fill_circle(x, y, r + w, paper);
    c.fill_circle(x, y, r, ink);
    // In front of the planet the ring has an edge of its own.
    half(c, 0.0, w * 3.0, paper);
    half(c, 0.0, w, ink);
}

const ROUND: f32 = 18.0;

/// A window's frame and its shadow, with a light edge: the table behind it is dark.
fn frame(c: &mut Canvas, r: Rect) {
    c.fill_rounded(
        Rect::new(r.x - 2, r.y - 2, r.w + 12, r.h + 12),
        ROUND + 2.0,
        PAPER,
    );
    c.fill_rounded(Rect::new(r.x + 8, r.y + 8, r.w, r.h), ROUND, INK);
    c.fill_rounded(r, ROUND, INK);
    c.fill_rounded(
        Rect::new(r.x + 3, r.y + 3, r.w - 6, r.h - 6),
        ROUND - 3.0,
        PAPER,
    );
}

/// One line of text in the middle of `r`'s height.
fn line(c: &mut Canvas, t: &mut Text, s: &str, style: &TextStyle, r: Rect, align: Align) {
    let h = t.measure(s, style, Some(r.w), Some(1)).1;
    let y = r.y + (r.h as i32 - h as i32) / 2;
    t.draw(c, s, style, Rect::new(r.x, y, r.w, h), align, Some(1));
}

/// A button of a dialog; the `main` one is black.
fn push_button(c: &mut Canvas, t: &mut Text, r: Rect, label: &str, main: bool) {
    let round = r.h as f32 / 2.0;
    c.fill_rounded(r, round, INK);
    if !main {
        c.fill_rounded(
            Rect::new(r.x + 3, r.y + 3, r.w - 6, r.h - 6),
            round - 3.0,
            PAPER,
        );
    }
    let style = LABEL.weight(600).color(if main { PAPER } else { INK });
    line(c, t, label, &style, r, Align::Center);
}

/// The strip above the bar, which is Rosie's to touch: a sky, the game's name, and the
/// handle her quick settings are pulled down by.
fn draw_sky(c: &mut Canvas, t: &mut Text) {
    c.fill_rect(SKY, INK);
    let name = Rect::new(66, 0, 250, SKY.h);
    let handle = Rect::new(SW / 2 - 36, 10, 72, 6);
    stars(
        c,
        Rect::new(
            name.right(),
            0,
            (handle.x - 12 - name.right()) as u32,
            SKY.h,
        ),
    );
    stars(
        c,
        Rect::new(
            handle.right() + 12,
            0,
            (SW - handle.right() - 12) as u32,
            SKY.h,
        ),
    );
    planet(c, 34.0, 21.0, 10.0, PAPER, INK);
    line(
        c,
        t,
        "SPACE CADET",
        &LABEL.weight(700).color(PAPER),
        name,
        Align::Left,
    );
    c.fill_rounded(handle, 3.0, LINE);
}

/// The menu bar, under the sky: the menus at the left; at the right what the PC had keys for.
/// `state`: of the table, if there is one.
pub fn draw_bar(c: &mut Canvas, t: &mut Text, state: Option<State>, open: Option<Menu>) -> Hits {
    draw_sky(c, t);
    c.fill_rect(BAR, INK);
    let mut hits = Vec::new();
    // What is seen of a button; the touch goes to the bar's whole height.
    let pill = |c: &mut Canvas, r: Rect, full: bool| {
        let r = Rect::new(r.x + 3, r.y + 6, r.w - 6, r.h - 12);
        let round = r.h as f32 / 2.0;
        c.fill_rounded(r, round, PAPER);
        if !full {
            c.fill_rounded(
                Rect::new(r.x + 2, r.y + 2, r.w - 4, r.h - 4),
                round - 2.0,
                INK,
            );
        }
        if full {
            INK
        } else {
            PAPER
        }
    };
    let bold = LABEL.weight(600);
    for (m, label, x, w) in [
        (Menu::Game, "Game", 6, 104u32),
        (Menu::Options, "Options", 112, 126),
        (Menu::Help, "Help", 240, 94),
    ] {
        let r = Rect::new(x, BAR.y, w, BAR.h);
        let on = open == Some(m);
        let ink = pill(c, r, on);
        line(c, t, label, &bold.color(ink), r, Align::Center);
        hits.push((r, if on { Act::Close } else { Act::Open(m) }));
    }
    let on = state.unwrap_or_default();
    let (pause, icon) = if on.paused {
        ("Resume", "play")
    } else {
        ("Pause", "pause")
    };
    for (label, icon, x, w, act) in [
        ("New Game", "rocket-launch", 408, 196u32, Act::NewGame),
        (pause, icon, 604, 156, Act::Pause),
    ] {
        if state.is_none() || act == Act::Pause && !on.playing {
            continue;
        }
        let r = Rect::new(x, BAR.y, w, BAR.h);
        let ink = pill(c, r, true);
        icons::draw_solid(
            c,
            Icon::Hero(icon),
            Rect::new(x + 16, r.y + 19, 26, 26),
            ink,
        );
        let text = Rect::new(x + 42, r.y, w - 54, r.h);
        line(c, t, label, &bold.color(ink), text, Align::Center);
        hits.push((r, act));
    }
    let x = Rect::new(SW - 65, BAR.y, 62, BAR.h);
    let ink = pill(c, x, false);
    icons::draw(c, Icon::Close, Rect::new(x.x + 16, x.y + 17, 30, 30), ink);
    hits.push((x, Act::Exit));
    hits
}

fn arrow(i: Input) -> Icon {
    Icon::Hero(match i {
        Input::BumpRight => "arrow-left",
        Input::BumpLeft => "arrow-right",
        Input::BumpUp => "arrow-up",
        _ => "arrow-down",
    })
}

/// Only black and white in `r`, for the quick mode.
fn crisp(c: &mut Canvas, r: Rect) {
    let w = c.width as usize;
    for y in r.y as usize..r.bottom() as usize {
        for p in &mut c.pixels[y * w + r.x as usize..y * w + r.right() as usize] {
            *p = if *p < 128 { INK } else { PAPER };
        }
    }
}

/// The night the column's buttons stand in.
pub fn draw_column(c: &mut Canvas) {
    let x = TABLE.right();
    c.fill_rect(Rect::new(x, TABLE.y, (SW - x) as u32, TABLE.h), INK);
}

/// One of the bumps, held or not: a round button on a ring, as on an arcade cabinet.
pub fn draw_bump(c: &mut Canvas, i: Input, down: bool) {
    let Some(r) = button(i).filter(|_| i != Input::Plunger) else {
        return;
    };
    c.fill_rect(r, INK);
    let (x, y) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
    c.stroke_circle(x, y, 31.0, 3.0, PAPER);
    if !down {
        c.fill_circle(x, y, 26.0, PAPER);
    }
    let at = Rect::new(x as i32 - 17, y as i32 - 17, 34, 34);
    icons::draw(c, arrow(i), at, if down { PAPER } else { INK });
    crisp(c, r);
}

/// The plunger pulled `step` of [`KNOB_STEPS`]: how hard the ball will go, the knob on its
/// scale, and the spring under it, pressed as far as the knob is down.
pub fn draw_plunger(c: &mut Canvas, t: &mut Text, step: u8) {
    let r = PLUNGER;
    let step = step.min(KNOB_STEPS);
    let percent = step as i32 * 100 / KNOB_STEPS as i32;
    c.fill_rect(r, INK);
    let head = Rect::new(r.x, r.y, r.w, 44);
    if step == 0 {
        line(
            c,
            t,
            "PULL",
            &LABEL.weight(700).color(PAPER),
            head,
            Align::Center,
        );
    } else {
        c.fill_rounded(head, 10.0, PAPER);
        line(
            c,
            t,
            &percent.to_string(),
            &LABEL.weight(700),
            head,
            Align::Center,
        );
    }
    let tube = Rect::new(r.x, r.y + 50, r.w, r.h - 50);
    c.stroke_rounded(tube, 22.0, 3.0, PAPER);
    let mid = r.x + r.w as i32 / 2 - 5;
    let at = |s: i32| KNOB_REST + (KNOB_FULL - KNOB_REST) * s / KNOB_STEPS as i32;
    let y = at(step as i32);
    // The scale: what the knob has passed is lit.
    for s in 0..=KNOB_STEPS as i32 {
        let w = if s % 5 == 0 { 12 } else { 7 };
        let h = if s <= step as i32 && step > 0 { 9 } else { 2 };
        c.fill_rect(
            Rect::new(tube.right() - 6 - w, at(s) - h / 2, w as u32, h as u32),
            PAPER,
        );
    }
    // The foot the spring stands on.
    let foot = Rect::new(tube.x + 8, tube.bottom() - 50, tube.w - 16, 42);
    c.fill_rounded(foot, 14.0, PAPER);
    let icon = Rect::new(foot.x + foot.w as i32 / 2 - 15, foot.y + 6, 30, 30);
    icons::draw(c, arrow(Input::Plunger), icon, INK);
    // The spring: its coils' fronts lean one way, their thin backs the other.
    let (from, to) = ((y + 22) as f32, (foot.y - 2) as f32);
    let turns = 8;
    let turn = (to - from) / turns as f32;
    for k in 0..turns {
        let top = from + turn * k as f32;
        let (left, right) = (mid as f32 - 15.0, mid as f32 + 15.0);
        c.line(right, top, left, top + turn * 0.4, 1.5, PAPER);
        c.line(left, top + turn * 0.4, right, top + turn, 4.0, PAPER);
    }
    // The knob, with a dark edge against the spring and a shine.
    let (x, y) = (mid as f32, y as f32);
    c.fill_circle(x, y, 25.0, INK);
    c.fill_circle(x, y, 22.0, PAPER);
    c.stroke_circle(x, y, 15.0, 2.0, INK);
    c.fill_circle(x - 5.0, y - 5.0, 3.0, INK);
    crisp(c, r);
}

/// The side panel cut in two that stand side by side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Side {
    /// Each half: from the engine's picture, to the screen.
    pub halves: [(Box4, Rect); 2],
    texts: [Box4; 2],
}

impl Side {
    /// Cut `screen`'s side panel. The cut goes where it goes through nothing: outside every
    /// box, and at the quietest row of what is drawn there.
    pub fn new(screen: &[u32], stride: usize, layout: &Layout) -> Side {
        let (x, w) = (layout.table, stride - layout.table);
        let height = screen.len() / stride;
        let busy = |y: usize| -> u64 {
            let row = |y: usize| &screen[y * stride + x..y * stride + x + w];
            let (a, b) = (row(y - 1), row(y));
            let down = a
                .iter()
                .zip(b)
                .map(|(a, b)| luma(*a).abs_diff(luma(*b)) as u64);
            let across = b.windows(2).map(|p| luma(p[0]).abs_diff(luma(p[1])) as u64);
            down.sum::<u64>() + across.sum::<u64>()
        };
        let middle = height / 2;
        let cut = (height * 2 / 5..=height * 3 / 5)
            .filter(|y| layout.boxes.iter().all(|b| *y <= b.y || *y >= b.y + b.h))
            .min_by_key(|y| (busy(*y), y.abs_diff(middle)))
            .unwrap_or(middle);
        let tallest = cut.max(height - cut);
        // The largest that fits both ways, in 64ths.
        let k = (SIDE.h as usize * 64 / tallest).min((SIDE.w as usize - 12) / 2 * 64 / w.max(1));
        let (dw, gap) = (w * k / 64, 6);
        let left = (SIDE.w as usize - 2 * dw - gap) / 2;
        let half = |i: usize, y: usize, h: usize| {
            (
                Box4 { x, y, w, h },
                Rect::new(
                    (left + i * (dw + gap)) as i32,
                    SIDE.y + ((SIDE.h as usize - h * k / 64) / 2) as i32,
                    dw as u32,
                    (h * k / 64) as u32,
                ),
            )
        };
        Side {
            halves: [half(0, 0, cut), half(1, cut, height - cut)],
            texts: [layout.boxes[3], layout.boxes[4]],
        }
    }

    /// Where a box of the engine's picture is on the screen.
    fn place(&self, b: Box4) -> Rect {
        let (s, d) = self
            .halves
            .iter()
            .find(|(s, _)| b.y < s.y + s.h)
            .unwrap_or(&self.halves[1]);
        let fx = |v: usize| (v * d.w as usize / s.w.max(1)) as i32;
        let (x0, y0) = (fx(b.x.saturating_sub(s.x)), fx(b.y.saturating_sub(s.y)));
        Rect::new(d.x + x0, d.y + y0, fx(b.w) as u32, fx(b.h) as u32)
    }

    pub fn draw(
        &self,
        c: &mut Canvas,
        t: &mut Text,
        screen: &[u32],
        stride: usize,
        greys: &[u8; 256],
        texts: &[String; 2],
    ) {
        c.fill_rect(
            Rect::new(0, BAR.bottom(), SW as u32, (TABLE.y - BAR.bottom()) as u32),
            INK,
        );
        // Stars at both sides, where the panel leaves room.
        let (left, right) = (self.halves[0].1.x, self.halves[1].1.right());
        let band = |x: i32, w: i32| {
            Rect::new(
                x,
                BAR.bottom(),
                w.max(0) as u32,
                (TABLE.y - BAR.bottom()) as u32,
            )
        };
        for r in [band(0, left - 4), band(right + 4, SW - right - 4)] {
            if !r.is_empty() {
                stars(c, r);
            }
        }
        for (s, d) in &self.halves {
            scale(c, screen, stride, *s, *d, greys);
        }
        for (b, s) in self.texts.iter().zip(texts) {
            let r = self.place(*b);
            c.fill_rect(r, INK);
            message(
                c,
                t,
                s,
                Rect::new(
                    r.x + 6,
                    r.y + 2,
                    r.w.saturating_sub(12),
                    r.h.saturating_sub(4),
                ),
            );
        }
    }
}

/// A piece of the engine's picture at another size, each dot between its neighbours, in the
/// panel's 16 greys.
fn scale(c: &mut Canvas, screen: &[u32], stride: usize, s: Box4, d: Rect, greys: &[u8; 256]) {
    let (dw, dh) = (d.w as usize, d.h as usize);
    if s.w == 0 || s.h == 0 || dw == 0 || dh == 0 {
        return;
    }
    let src: Vec<u8> = (s.y..s.y + s.h)
        .flat_map(|y| &screen[y * stride + s.x..y * stride + s.x + s.w])
        .map(|p| greys[luma(*p) as usize])
        .collect();
    // The place in the source, in 256ths, and its share of the next dot.
    let at = |i: usize, n: usize, m: usize| {
        let p = ((2 * i + 1) * n * 128 / m).saturating_sub(128);
        (
            p >> 8,
            (p >> 8).min(n - 1).saturating_add(1).min(n - 1),
            (p & 255) as u32,
        )
    };
    let columns: Vec<_> = (0..dw).map(|i| at(i, s.w, dw)).collect();
    let width = c.width as usize;
    for y in 0..dh {
        let (y0, y1, fy) = at(y, s.h, dh);
        let (a, b) = (&src[y0 * s.w..][..s.w], &src[y1 * s.w..][..s.w]);
        let out = &mut c.pixels[(d.y as usize + y) * width + d.x as usize..][..dw];
        for (o, (x0, x1, fx)) in out.iter_mut().zip(&columns) {
            let mix = |r: &[u8]| r[*x0] as u32 * (256 - fx) + r[*x1] as u32 * fx;
            *o = quantize16(((mix(a) * (256 - fy) + mix(b) * fy) >> 16) as u8);
        }
    }
}

/// White on black, as large as fits.
fn message(c: &mut Canvas, t: &mut Text, s: &str, r: Rect) {
    if s.is_empty() || r.is_empty() {
        return;
    }
    let mut style = TextStyle::new(Family::Sans, 13.0, 600, 1.15).color(PAPER);
    let mut h = t.measure(s, &style, Some(r.w), None).1;
    while h > r.h && style.size_pt > 7.5 {
        style.size_pt -= 0.5;
        h = t.measure(s, &style, Some(r.w), None).1;
    }
    let y = r.y + (r.h as i32 - h as i32).max(0) / 2;
    t.draw(
        c,
        s,
        &style,
        Rect::new(r.x, y, r.w, r.h),
        Align::Center,
        None,
    );
}

struct Row<'a> {
    icon: Option<&'static str>,
    label: String,
    value: &'a str,
    checked: bool,
    act: Option<Act>,
}

/// Draw what stands over the table. Returns the place it takes (its shadow too) and what can
/// be touched on it.
pub fn draw_over(c: &mut Canvas, t: &mut Text, over: &Over, s: &Shown) -> (Rect, Hits) {
    match over {
        Over::Menu(m) => draw_menu(c, t, *m, s),
        Over::Scores { new, edit } => draw_scores(c, t, *new, edit.as_deref(), s),
        Over::Controls => {
            let rows = [
                ("Left flipper", "Touch the left half of the table. The page back key."),
                ("Right flipper", "Touch the right half of the table. The page forward key."),
                ("Plunger", "Pull the knob beside the table down, and let go. The further down, the harder the ball goes. Push it back up and the ball stays."),
                ("Table bump", "The arrows above the plunger. Too much of it is a tilt."),
                ("Quick settings", "Swipe down from the top of the screen. The game waits for you."),
                ("USB keyboard", "Z and / flip, Space is the plunger (the longer, the harder), X, . and Up bump. F2 new game, F3 pause."),
            ];
            dialog(c, t, "Player Controls", 660, &[("OK", Act::Close)], |t, w, mut c, y| {
                let mut h = 0;
                for (name, how) in rows {
                    let lines = t.measure(how, &CAPTION.color(INK_2), Some(w - 200), None).1.max(34);
                    if let Some((c, x)) = c.as_mut() {
                        t.draw(c, name, &LABEL, Rect::new(*x, y + h, 190, 40), Align::Left, Some(1));
                        t.draw(c, how, &CAPTION.color(INK_2), Rect::new(*x + 200, y + h + 2, w - 200, lines), Align::Left, None);
                    }
                    h += lines as i32 + 18;
                }
                h
            })
        }
        Over::Topics => paragraphs(c, t, "Help Topics", &[
            "Pull the plunger down, let go, and keep it on the table with the flippers. Three balls make a game.",
            "You are a cadet of the space fleet. Hit the mission targets to choose a mission, and go up the launch ramp to accept it. The panel above the table says what to do next.",
            "Missions done bring you up the ranks, from Cadet to Fleet Admiral.",
            "The lights in the middle of the table are your progress; the row of lights on the left is your fuel. Out of fuel, the mission is off.",
        ]),
        Over::About => paragraphs(c, t, "About Pinball", &[
            "3D Pinball - Space Cadet, on e-ink.",
            "The engine is SpaceCadetPinball by Andrey Muzychenko and contributors (MIT licence), from the game by Cinematronics and Maxis.",
            "The game's own data is yours: this app comes with none.",
        ]),
        Over::Paused => draw_paused(c, t),
        Over::NoData(why) => {
            let body = [
                why.as_str(),
                "Copy the files of a 3D Pinball you own to the reader's books folder from a computer: PINBALL.DAT with its sounds (the WAV files), or CADET.DAT of Full Tilt! Pinball with its SOUND folder. Any folder will do.",
            ];
            let buttons = [("Look Again", Act::LookAgain), ("Exit", Act::Exit)];
            text_dialog(c, t, "Space Cadet needs its table", &body, &buttons)
        }
    }
}

/// The plate on a table that stands still. All of it goes on with the game.
fn draw_paused(c: &mut Canvas, t: &mut Text) -> (Rect, Hits) {
    const W: u32 = 440;
    const H: u32 = 380;
    let r = Rect::new(
        TABLE.x + (TABLE.w - W) as i32 / 2,
        TABLE.y + (TABLE.h - H) as i32 / 2,
        W,
        H,
    );
    c.fill_rounded(r, ROUND, PAPER);
    let night = Rect::new(r.x + 4, r.y + 4, W - 8, H - 8);
    c.fill_rounded(night, ROUND - 4.0, INK);
    let middle = r.x + W as i32 / 2;
    // (Not behind the planet and the words.)
    stars(c, Rect::new(r.x + 14, r.y + 14, 88, H - 120));
    stars(c, Rect::new(r.right() - 102, r.y + 14, 88, H - 120));
    planet(c, middle as f32, (r.y + 90) as f32, 42.0, PAPER, INK);
    let row = |y: i32, h: u32| Rect::new(r.x + 20, r.y + y, W - 40, h);
    line(
        c,
        t,
        "Paused",
        &HEADLINE.color(PAPER),
        row(164, 50),
        Align::Center,
    );
    line(
        c,
        t,
        "Your ball floats in space",
        &CAPTION.color(PAPER),
        row(216, 34),
        Align::Center,
    );
    let go = Rect::new(middle - 120, r.y + 276, 240, 72);
    c.fill_rounded(go, 36.0, PAPER);
    icons::draw_solid(
        c,
        Icon::Hero("play"),
        Rect::new(go.x + 36, go.y + 20, 32, 32),
        INK,
    );
    let label = Rect::new(go.x + 72, go.y, go.w - 100, go.h);
    line(c, t, "Resume", &LABEL.weight(600), label, Align::Center);
    (r, vec![(go, Act::Pause), (r, Act::Pause)])
}

fn draw_menu(c: &mut Canvas, t: &mut Text, m: Menu, s: &Shown) -> (Rect, Hits) {
    let row = |icon: &'static str, label: &str, act: Act| {
        Some(Row {
            icon: Some(icon),
            label: label.into(),
            value: "",
            checked: false,
            act: Some(act),
        })
    };
    let when = |on: bool, r: Option<Row<'static>>| {
        r.map(|r| Row {
            act: r.act.filter(|_| on),
            ..r
        })
    };
    let own = s.state.playing && !s.state.demo;
    let (x, rows): (i32, Vec<Option<Row>>) = match m {
        Menu::Game => (
            6,
            vec![
                row("rocket-launch", "New Game", Act::NewGame),
                when(
                    own && !s.state.paused,
                    row("bolt", "Launch Ball", Act::Launch),
                ),
                when(
                    s.state.playing,
                    row(
                        if s.state.paused { "play" } else { "pause" },
                        if s.state.paused {
                            "Resume Game"
                        } else {
                            "Pause Game"
                        },
                        Act::Pause,
                    ),
                ),
                None,
                row("trophy", "High Scores...", Act::Scores),
                row(
                    "film",
                    if s.state.demo { "End Demo" } else { "Demo" },
                    Act::Demo,
                ),
                None,
                row("arrow-right-start-on-rectangle", "Exit", Act::Exit),
            ],
        ),
        Menu::Options => {
            let mut rows: Vec<Option<Row>> = (1..=4)
                .map(|n| {
                    Some(Row {
                        icon: None,
                        label: format!("{n} Player{}", if n == 1 { "" } else { "s" }),
                        value: "",
                        checked: s.settings.players == n,
                        act: Some(Act::Players(n)),
                    })
                })
                .collect();
            if s.tables.len() > 1 {
                rows.push(None);
                rows.extend(s.tables.iter().map(|x| {
                    Some(Row {
                        icon: None,
                        label: x.kind.title().into(),
                        value: "",
                        checked: Some(x.kind) == s.kind,
                        act: Some(Act::Table(x.kind)),
                    })
                }));
            }
            rows.push(None);
            rows.push(Some(Row {
                icon: Some("sun"),
                label: "Picture".into(),
                value: s.settings.light.name(),
                checked: false,
                act: Some(Act::Light),
            }));
            rows.push(Some(Row {
                icon: Some("sparkles"),
                label: "Clean When Still".into(),
                value: "",
                checked: s.settings.clean,
                act: Some(Act::Clean),
            }));
            rows.push(None);
            rows.push(row("hand-raised", "Player Controls...", Act::Controls));
            (112, rows)
        }
        Menu::Help => (
            240,
            vec![
                row("question-mark-circle", "Help Topics", Act::Topics),
                None,
                row("information-circle", "About Pinball", Act::About),
            ],
        ),
    };
    const ROW: i32 = 60;
    const RULE: i32 = 14;
    let h: i32 = rows
        .iter()
        .map(|r| if r.is_some() { ROW } else { RULE })
        .sum();
    let r = Rect::new(x, BAR.bottom() + 2, 400, h as u32 + 16);
    frame(c, r);
    let mut hits = Vec::new();
    let mut y = r.y + 8;
    for row in rows {
        let Some(row) = row else {
            c.fill_rect(Rect::new(r.x + 14, y + RULE / 2, r.w - 28, 2), INK);
            y += RULE;
            continue;
        };
        let at = Rect::new(r.x + 3, y, r.w - 6, ROW as u32);
        let ink = if row.act.is_some() { INK } else { INK_3 };
        let left = Rect::new(at.x + 12, y + 15, 30, 30);
        match row.icon {
            _ if row.checked => icons::draw(c, Icon::Check, left, INK),
            Some(name) => icons::draw(c, Icon::Hero(name), left, ink),
            None => {}
        }
        let style = MENU_ITEM.color(ink);
        let inner = Rect::new(at.x + 54, y, at.w - 74, ROW as u32);
        line(c, t, &row.label, &style, inner, Align::Left);
        if !row.value.is_empty() {
            line(c, t, row.value, &CAPTION.color(INK_2), inner, Align::Right);
        }
        if let Some(act) = row.act {
            hits.push((at, act));
        }
        y += ROW;
    }
    (Rect::new(r.x - 2, r.y - 2, r.w + 12, r.h + 12), hits)
}

/// The body of a dialog: draws itself at `(canvas, x)` from `y` down when given them, and
/// returns its height either way.
type Body<'b> = &'b mut dyn FnMut(&mut Text, u32, Option<(&mut Canvas, i32)>, i32) -> i32;

fn window(
    c: &mut Canvas,
    t: &mut Text,
    title: &str,
    w: u32,
    bottom: i32,
    buttons: &[(&str, Act)],
    body: Body,
) -> (Rect, Hits) {
    const CAPTION_H: i32 = 60;
    let inner = w - 56;
    let h = CAPTION_H + 24 + body(t, inner, None, 0) + if buttons.is_empty() { 8 } else { 88 };
    let x = (SW - w as i32) / 2;
    let y = (BAR.bottom() + (bottom - BAR.bottom() - h - 8) / 2).max(BAR.bottom() + 6);
    let r = Rect::new(x, y, w, h as u32);
    frame(c, r);
    // The caption: a piece of sky, round at the top as the frame is.
    c.fill_rounded(Rect::new(x, y, w, CAPTION_H as u32), ROUND, INK);
    c.fill_rect(
        Rect::new(x, y + CAPTION_H / 2, w, CAPTION_H as u32 / 2),
        INK,
    );
    let named = x + 20 + t.width(title, &LABEL.weight(600)) as i32 + 20;
    if named < x + w as i32 - 80 {
        stars(
            c,
            Rect::new(
                named,
                y + 4,
                (x + w as i32 - 76 - named) as u32,
                CAPTION_H as u32 - 8,
            ),
        );
    }
    let title_at = Rect::new(x + 20, y, w - 90, CAPTION_H as u32);
    line(
        c,
        t,
        title,
        &LABEL.weight(600).color(PAPER),
        title_at,
        Align::Left,
    );
    let mut hits = Vec::new();
    if let Some((_, last)) = buttons.last() {
        let close = Rect::new(r.right() - 64, y, 64, CAPTION_H as u32);
        icons::draw(
            c,
            Icon::Close,
            Rect::new(close.x + 14, y + 12, 36, 36),
            PAPER,
        );
        hits.push((close, *last));
    }
    body(t, inner, Some((c, x + 28)), y + CAPTION_H + 24);
    let mut bx = r.right() - 28;
    for (i, (label, act)) in buttons.iter().rev().enumerate() {
        let bw = t.width(label, &LABEL) + 56;
        bx -= bw as i32;
        let b = Rect::new(bx, r.bottom() - 82, bw, 58);
        push_button(c, t, b, label, i == 0);
        hits.push((b, *act));
        bx -= 14;
    }
    (Rect::new(r.x - 2, r.y - 2, r.w + 12, r.h + 12), hits)
}

fn dialog(
    c: &mut Canvas,
    t: &mut Text,
    title: &str,
    w: u32,
    buttons: &[(&str, Act)],
    mut body: impl FnMut(&mut Text, u32, Option<(&mut Canvas, i32)>, i32) -> i32,
) -> (Rect, Hits) {
    window(c, t, title, w, SH, buttons, &mut body)
}

fn text_dialog(
    c: &mut Canvas,
    t: &mut Text,
    title: &str,
    body: &[&str],
    buttons: &[(&str, Act)],
) -> (Rect, Hits) {
    dialog(c, t, title, 660, buttons, |t, w, mut c, y| {
        let mut h = 0;
        for p in body.iter().filter(|p| !p.is_empty()) {
            let ph = t.measure(p, &BODY, Some(w), None).1;
            if let Some((c, x)) = c.as_mut() {
                t.draw(c, p, &BODY, Rect::new(*x, y + h, w, ph), Align::Left, None);
            }
            h += ph as i32 + 16;
        }
        h
    })
}

fn paragraphs(c: &mut Canvas, t: &mut Text, title: &str, body: &[&str]) -> (Rect, Hits) {
    text_dialog(c, t, title, body, &[("OK", Act::Close)])
}

/// 1,234,567.
pub fn commas(n: i32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, d) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d);
    }
    out
}

fn draw_scores(
    c: &mut Canvas,
    t: &mut Text,
    new: Option<usize>,
    edit: Option<&str>,
    s: &Shown,
) -> (Rect, Hits) {
    let mut body = |t: &mut Text, w: u32, mut c: Option<(&mut Canvas, i32)>, y: i32| {
        const ROW: i32 = 62;
        let rank = 70;
        let score = 220;
        if let Some((c, x)) = c.as_mut() {
            let head = CAPTION.color(INK_2);
            let at = |dx: i32, w: u32, k: i32| Rect::new(*x + dx, y + k, w, ROW as u32);
            let name_w = w - rank as u32 - score;
            line(
                c,
                t,
                "Rank",
                &head,
                Rect::new(*x, y, rank as u32, 30),
                Align::Left,
            );
            line(
                c,
                t,
                "Name",
                &head,
                Rect::new(*x + rank, y, name_w, 30),
                Align::Left,
            );
            line(
                c,
                t,
                "Score",
                &head,
                Rect::new(*x + rank + name_w as i32, y, score, 30),
                Align::Right,
            );
            for i in 0..PLACES {
                let k = 34 + i as i32 * ROW;
                c.fill_rect(Rect::new(*x, y + k, w, 2), INK);
                let mine = new == Some(i);
                if mine && edit.is_none() {
                    c.fill_rect(Rect::new(*x, y + k + 2, w, ROW as u32 - 2), FILL);
                }
                if i == 0 {
                    icons::draw_solid(
                        c,
                        Icon::Hero("trophy"),
                        Rect::new(*x + 2, y + k + 16, 32, 32),
                        INK,
                    );
                } else {
                    let n = (i + 1).to_string();
                    line(c, t, &n, &BODY, at(10, rank as u32, k), Align::Left);
                }
                let Some(e) = s.scores.get(i) else { continue };
                let strong = if mine { BODY.weight(600) } else { BODY };
                if let (true, Some(typed)) = (mine, edit) {
                    let f = Rect::new(*x + rank - 10, y + k + 7, name_w, ROW as u32 - 12);
                    c.fill_rect(f, INK);
                    c.fill_rect(Rect::new(f.x + 2, f.y + 2, f.w - 4, f.h - 4), PAPER);
                    let tw = t.width(typed, &strong).min(name_w - 30);
                    line(c, t, typed, &strong, at(rank, name_w - 24, k), Align::Left);
                    c.fill_rect(
                        Rect::new(*x + rank + tw as i32 + 3, f.y + 10, 3, f.h - 20),
                        INK,
                    );
                } else {
                    line(c, t, &e.name, &strong, at(rank, name_w, k), Align::Left);
                }
                line(
                    c,
                    t,
                    &commas(e.score),
                    &strong,
                    at(w as i32 - score as i32, score, k),
                    Align::Right,
                );
            }
        }
        34 + PLACES as i32 * ROW + 16
    };
    match edit {
        Some(_) => window(
            c,
            t,
            "New High Score",
            700,
            ABOVE_KEYBOARD,
            &[("OK", Act::Close)],
            &mut body,
        ),
        None => window(
            c,
            t,
            "High Scores",
            700,
            SH,
            &[("Clear", Act::ClearScores), ("OK", Act::Close)],
            &mut body,
        ),
    }
}

/// Shown in place of the table while it is read from the card.
pub fn draw_loading(c: &mut Canvas, t: &mut Text) {
    c.fill_rect(TABLE, INK);
    stars(c, Rect::new(TABLE.x, TABLE.y, TABLE.w, 200));
    stars(c, Rect::new(TABLE.x, TABLE.bottom() - 190, TABLE.w, 190));
    let middle = TABLE.x as f32 + TABLE.w as f32 / 2.0;
    planet(c, middle, (TABLE.y + 330) as f32, 86.0, PAPER, INK);
    let row = |y: i32, h: u32| Rect::new(TABLE.x, TABLE.y + y, TABLE.w, h);
    line(
        c,
        t,
        "Space Cadet",
        &DISPLAY.color(PAPER),
        row(480, 70),
        Align::Center,
    );
    line(
        c,
        t,
        "Fuelling the ship...",
        &BODY.color(PAPER),
        row(556, 40),
        Align::Center,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_input_has_a_place_and_none_overlap() {
        assert_eq!(hit(10, 900), Some(Input::Left));
        assert_eq!(hit(PW as i32 - 10, 900), Some(Input::Right));
        assert_eq!(hit(10, 100), None);
        for i in Input::ALL {
            let Some(r) = button(i) else { continue };
            assert_eq!(hit(r.x + 5, r.bottom() - 1), Some(i));
            assert!(r.w >= 56 && r.h >= 56, "{i:?} is large enough to touch");
            assert!(r.x >= TABLE.right() && r.right() <= SW && r.bottom() <= SH);
            assert_eq!(hit(r.x + 5, r.y + 5), Some(i));
        }
    }

    #[test]
    fn the_knob_is_where_the_finger_is() {
        assert_eq!((pull_at(PLUNGER.y), pull_at(KNOB_REST)), (0.0, 0.0));
        assert_eq!((pull_at(KNOB_FULL), pull_at(SH)), (1.0, 1.0));
        assert_eq!(pull_at((KNOB_REST + KNOB_FULL) / 2), 0.5);
        assert!((KNOB_REST..=KNOB_FULL).all(|y| hit(PLUNGER.x + 30, y) == Some(Input::Plunger)));
        assert_eq!(
            (knob(0.0), knob(0.5), knob(1.0)),
            (0, KNOB_STEPS / 2, KNOB_STEPS)
        );
        // Every step looks different, in black and white, and stays in its place.
        let mut t = Text::new();
        let mut last = Vec::new();
        for step in 0..=KNOB_STEPS {
            let mut c = Canvas::new(SW as u32, SH as u32);
            c.fill(FILL);
            draw_plunger(&mut c, &mut t, step);
            assert!(c.pixels != last, "step {step}");
            for (i, p) in c.pixels.iter().enumerate() {
                let inside = PLUNGER.contains(i as i32 % SW, i as i32 / SW);
                assert!(if inside {
                    matches!(*p, INK | PAPER)
                } else {
                    *p == FILL
                });
            }
            last = c.pixels;
        }
    }

    #[test]
    fn nothing_to_touch_is_where_rosies_quick_settings_are() {
        let mut t = Text::new();
        let mut c = Canvas::new(SW as u32, SH as u32);
        for (state, open) in [
            (None, None),
            (
                Some(State {
                    playing: true,
                    ..State::default()
                }),
                Some(Menu::Game),
            ),
            (
                Some(State {
                    playing: true,
                    paused: true,
                    ..State::default()
                }),
                None,
            ),
        ] {
            let hits = draw_bar(&mut c, &mut t, state, open);
            for (i, (r, a)) in hits.iter().enumerate() {
                assert!(r.y >= SKY.bottom() && r.right() <= SW, "{a:?} {r:?}");
                assert!(r.w >= 56 && r.h >= 56, "{a:?} {r:?}");
                assert!(
                    hits[..i].iter().all(|(o, _)| o.right() <= r.x),
                    "{a:?} {r:?}"
                );
            }
        }
        assert!((0..SKY.bottom()).all(|y| hit(400, y).is_none()));
    }

    #[test]
    fn the_panel_is_cut_between_its_boxes() {
        let stride = 600;
        let layout = Layout {
            table: 376,
            boxes: [
                (392, 190, 192, 24),
                (400, 222, 24, 20),
                (540, 222, 24, 20),
                (392, 270, 192, 40),
                (392, 330, 192, 74),
            ]
            .map(|(x, y, w, h)| Box4 { x, y, w, h }),
        };
        let screen: Vec<u32> = (0..stride * 416)
            .map(|i| {
                if (i / stride) < 180 {
                    (i * 37) as u32
                } else {
                    0
                }
            })
            .collect();
        let s = Side::new(&screen, stride, &layout);
        let cut = s.halves[1].0.y;
        assert!(
            layout.boxes.iter().all(|b| cut <= b.y || cut >= b.y + b.h),
            "{cut}"
        );
        for (_, d) in s.halves {
            assert!(d.y >= SIDE.y && d.bottom() <= SIDE.bottom() && d.x >= 0 && d.right() <= SW);
        }
        assert!(s.halves[0].1.right() < s.halves[1].1.x);
        let info = s.place(layout.boxes[3]);
        assert!(
            s.halves[1].1.contains(info.x, info.y)
                && s.halves[1].1.contains(info.right() - 1, info.bottom() - 1)
        );
    }

    #[test]
    fn dialogs_fit_and_can_be_left() {
        let settings = Settings::default();
        let table = |kind| Table {
            path: "x".into(),
            kind,
        };
        let tables = [
            table(Kind::SpaceCadet),
            table(Kind::FullTilt),
            table(Kind::Demo),
        ];
        let scores = vec![
            Score {
                name: "A name as long as a name may be".into(),
                score: 1_000_000_000
            };
            5
        ];
        let s = Shown {
            settings: &settings,
            tables: &tables,
            kind: Some(Kind::FullTilt),
            state: State {
                playing: true,
                ..State::default()
            },
            scores: &scores,
        };
        let mut t = Text::new();
        for over in [
            Over::Menu(Menu::Game),
            Over::Menu(Menu::Options),
            Over::Menu(Menu::Help),
            Over::Scores {
                new: Some(2),
                edit: None,
            },
            Over::Scores {
                new: Some(4),
                edit: Some("Ada".into()),
            },
            Over::Controls,
            Over::Topics,
            Over::About,
            Over::Paused,
            Over::NoData("PINBALL.DAT is not whole.".into()),
        ] {
            let mut c = Canvas::new(SW as u32, SH as u32);
            let (r, hits) = draw_over(&mut c, &mut t, &over, &s);
            let low = if matches!(over, Over::Scores { edit: Some(_), .. }) {
                ABOVE_KEYBOARD
            } else {
                SH
            };
            assert!(
                r.x >= 0 && r.y >= SKY.bottom() && r.right() <= SW && r.bottom() <= low,
                "{over:?}: {r:?}"
            );
            assert!(!hits.is_empty());
            for (h, a) in &hits {
                assert!(
                    h.w >= 56 && h.h >= 56 && r.contains(h.x, h.y),
                    "{over:?} {a:?} {h:?}"
                );
            }
        }
        assert_eq!(
            (commas(5), commas(1234), commas(1_000_000_000)),
            ("5".into(), "1,234".into(), "1,000,000,000".into())
        );
    }
}
