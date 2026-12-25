//! The game's own window, laid out for the reader held upright: the menu bar (Game, Options,
//! Help), the side panel with the title, the score and the messages (beside the table on the
//! PC, above it here), the table, and the dialogs. Beside the table is the column a hand
//! reaches: the bumps and the plunger.

use rosie_app::rosie_ui::canvas::{quantize16, Canvas};
use rosie_app::rosie_ui::icons::{self, Icon};
use rosie_app::rosie_ui::text::{Align, Text};
use rosie_app::rosie_ui::theme::{
    Family, TextStyle, BODY, CAPTION, FILL, INK, INK_2, LABEL, PAPER, TITLE,
};
use rosie_app::rosie_ui::Rect;

use crate::data::{Kind, Settings, Table};
use crate::dots::{luma, PH, PW};
use crate::engine::{Box4, Input, Layout, Score, State, PLACES};

pub const SW: i32 = 825;
pub const SH: i32 = 1200;
pub const BAR: Rect = Rect::new(0, 0, SW as u32, 64);
/// The side panel's place, above the table.
pub const SIDE: Rect = Rect::new(0, 66, SW as u32, 298);
pub const TABLE: Rect = Rect::new(0, SH - PH as i32, PW as u32, PH as u32);
const COLUMN: i32 = TABLE.x + PW as i32 + 4;
const COLUMN_W: u32 = (SW - COLUMN - 2) as u32;
/// How far down the dialog for a new high score may reach: Rosie's keyboard is below.
pub const ABOVE_KEYBOARD: i32 = SH - rosie_app::rosie_ui::widget::KEYBOARD_H as i32;

/// A button of the column.
pub fn button(i: Input) -> Option<Rect> {
    let bump = |k: i32| Rect::new(COLUMN, TABLE.y + 4 + k * 100, COLUMN_W, 92);
    Some(match i {
        Input::BumpRight => bump(0),
        Input::BumpUp => bump(1),
        Input::BumpLeft => bump(2),
        Input::Plunger => Rect::new(COLUMN, TABLE.y + 312, COLUMN_W, PH as u32 - 316),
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

/// A window's frame and its shadow, with a light edge: the table behind it is dark.
fn frame(c: &mut Canvas, r: Rect) {
    c.fill_rect(Rect::new(r.x - 2, r.y - 2, r.w + 12, r.h + 12), PAPER);
    c.fill_rect(Rect::new(r.x + 8, r.y + 8, r.w, r.h), INK);
    c.fill_rect(r, INK);
    c.fill_rect(Rect::new(r.x + 3, r.y + 3, r.w - 6, r.h - 6), PAPER);
}

/// One line of text in the middle of `r`'s height.
fn line(c: &mut Canvas, t: &mut Text, s: &str, style: &TextStyle, r: Rect, align: Align) {
    let h = t.measure(s, style, Some(r.w), Some(1)).1;
    let y = r.y + (r.h as i32 - h as i32) / 2;
    t.draw(c, s, style, Rect::new(r.x, y, r.w, h), align, Some(1));
}

fn push_button(c: &mut Canvas, t: &mut Text, r: Rect, label: &str) {
    c.fill_rect(r, INK);
    c.fill_rect(Rect::new(r.x + 2, r.y + 2, r.w - 4, r.h - 4), PAPER);
    line(c, t, label, &LABEL, r, Align::Center);
}

/// The menu bar: the menus at the left; at the right what the PC had keys for. `state`: of the
/// table, if there is one.
pub fn draw_bar(c: &mut Canvas, t: &mut Text, state: Option<State>, open: Option<Menu>) -> Hits {
    c.fill_rect(BAR, PAPER);
    c.fill_rect(Rect::new(0, BAR.bottom() - 2, SW as u32, 2), INK);
    let mut hits = Vec::new();
    for (m, label, x, w) in [
        (Menu::Game, "Game", 4, 104u32),
        (Menu::Options, "Options", 108, 128),
        (Menu::Help, "Help", 236, 92),
    ] {
        let r = Rect::new(x, 0, w, BAR.h - 2);
        let on = open == Some(m);
        if on {
            c.fill_rect(r, INK);
        }
        let style = MENU_ITEM.color(if on { PAPER } else { INK });
        line(c, t, label, &style, r, Align::Center);
        hits.push((r, if on { Act::Close } else { Act::Open(m) }));
    }
    let on = state.unwrap_or_default();
    let pause = if on.paused { "Resume" } else { "Pause" };
    for (label, x, w, act) in [
        ("New Game", 474, 150u32, Act::NewGame),
        (pause, 632, 118, Act::Pause),
    ] {
        if state.is_none() || act == Act::Pause && !on.playing {
            continue;
        }
        push_button(c, t, Rect::new(x, 5, w, BAR.h - 12), label);
        hits.push((Rect::new(x, 0, w, BAR.h), act));
    }
    let x = Rect::new(SW - 68, 0, 64, BAR.h - 2);
    icons::draw(c, Icon::Close, Rect::new(x.x + 14, 13, 36, 36), INK);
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

/// The column's button of `i`, held or not. Black and white, for the quick mode.
pub fn draw_button(c: &mut Canvas, i: Input, down: bool) {
    let Some(r) = button(i) else { return };
    let (ink, paper) = if down { (PAPER, INK) } else { (INK, PAPER) };
    c.fill_rect(r, INK);
    c.fill_rect(Rect::new(r.x + 3, r.y + 3, r.w - 6, r.h - 6), paper);
    let icon = |y: i32| Rect::new(r.x + r.w as i32 / 2 - 20, y, 40, 40);
    if i != Input::Plunger {
        icons::draw(c, arrow(i), icon(r.y + 26), ink);
        return;
    }
    // The plunger: a knob on a rod, and the spring under it, short when it is pulled.
    let mid = r.x + r.w as i32 / 2;
    let top = r.y + if down { 250 } else { 40 };
    c.fill_rect(Rect::new(mid - 22, top, 44, 20), ink);
    c.fill_rect(Rect::new(mid - 6, top + 20, 12, 60), ink);
    let (from, to) = (top + 80, r.bottom() - 74);
    let turns = 9;
    for k in 0..turns {
        let y = from + (to - from) * k / turns;
        let next = from + (to - from) * (k + 1) / turns;
        let (a, b) = if k % 2 == 0 { (-20, 20) } else { (20, -20) };
        c.line(
            (mid + a) as f32,
            y as f32,
            (mid + b) as f32,
            next as f32,
            5.0,
            ink,
        );
    }
    icons::draw(c, arrow(i), icon(r.bottom() - 56), ink);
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
                ("Plunger", "Hold the plunger beside the table, and let go. The longer, the harder."),
                ("Table bump", "The arrows above the plunger. Too much of it is a tilt."),
                ("USB keyboard", "Z and / flip, Space is the plunger, X, . and Up bump. F2 new game, F3 pause."),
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
            "Launch the ball with the plunger and keep it on the table with the flippers. Three balls make a game.",
            "You are a cadet of the space fleet. Hit the mission targets to choose a mission, and go up the launch ramp to accept it. The panel above the table says what to do next.",
            "Missions done bring you up the ranks, from Cadet to Fleet Admiral.",
            "The lights in the middle of the table are your progress; the row of lights on the left is your fuel. Out of fuel, the mission is off.",
        ]),
        Over::About => paragraphs(c, t, "About Pinball", &[
            "3D Pinball - Space Cadet, on e-ink.",
            "The engine is SpaceCadetPinball by Andrey Muzychenko and contributors (MIT licence), from the game by Cinematronics and Maxis.",
            "The game's own data is yours: this app comes with none.",
        ]),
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

fn draw_menu(c: &mut Canvas, t: &mut Text, m: Menu, s: &Shown) -> (Rect, Hits) {
    let row = |label: &str, act: Act| {
        Some(Row {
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
            4,
            vec![
                row("New Game", Act::NewGame),
                when(own && !s.state.paused, row("Launch Ball", Act::Launch)),
                when(
                    s.state.playing,
                    row(
                        if s.state.paused {
                            "Resume Game"
                        } else {
                            "Pause Game"
                        },
                        Act::Pause,
                    ),
                ),
                None,
                row("High Scores...", Act::Scores),
                row(if s.state.demo { "End Demo" } else { "Demo" }, Act::Demo),
                None,
                row("Exit", Act::Exit),
            ],
        ),
        Menu::Options => {
            let mut rows: Vec<Option<Row>> = (1..=4)
                .map(|n| {
                    Some(Row {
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
                        label: x.kind.title().into(),
                        value: "",
                        checked: Some(x.kind) == s.kind,
                        act: Some(Act::Table(x.kind)),
                    })
                }));
            }
            rows.push(None);
            rows.push(Some(Row {
                label: "Picture".into(),
                value: s.settings.light.name(),
                checked: false,
                act: Some(Act::Light),
            }));
            rows.push(Some(Row {
                label: "Clean When Still".into(),
                value: "",
                checked: s.settings.clean,
                act: Some(Act::Clean),
            }));
            rows.push(None);
            rows.push(row("Player Controls...", Act::Controls));
            (108, rows)
        }
        Menu::Help => (
            236,
            vec![
                row("Help Topics", Act::Topics),
                None,
                row("About Pinball", Act::About),
            ],
        ),
    };
    const ROW: i32 = 60;
    const RULE: i32 = 14;
    let h: i32 = rows
        .iter()
        .map(|r| if r.is_some() { ROW } else { RULE })
        .sum();
    let r = Rect::new(x, BAR.bottom() - 2, 400, h as u32 + 16);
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
        if row.checked {
            icons::draw(c, Icon::Check, Rect::new(at.x + 12, y + 15, 30, 30), INK);
        }
        let style = MENU_ITEM.color(if row.act.is_some() {
            INK
        } else {
            rosie_app::rosie_ui::theme::INK_3
        });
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
    c.fill_rect(Rect::new(x, y, w, CAPTION_H as u32), INK);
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
    for (label, act) in buttons.iter().rev() {
        let bw = t.width(label, &LABEL) + 56;
        bx -= bw as i32;
        let b = Rect::new(bx, r.bottom() - 82, bw, 58);
        push_button(c, t, b, label);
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
                line(
                    c,
                    t,
                    &(i + 1).to_string(),
                    &BODY,
                    at(10, rank as u32, k),
                    Align::Left,
                );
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

/// Said in the middle of the table while it is read from the card.
pub fn draw_loading(c: &mut Canvas, t: &mut Text) {
    c.fill_rect(TABLE, INK);
    line(
        c,
        t,
        "Space Cadet",
        &TITLE.color(PAPER),
        TABLE,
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
            assert!(r.w >= 56 && r.h >= 56, "{i:?} is large enough to touch");
            assert!(r.x >= TABLE.right() && r.right() <= SW && r.bottom() <= SH);
            assert_eq!(hit(r.x + 5, r.y + 5), Some(i));
        }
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
                r.x >= 0 && r.right() <= SW && r.bottom() <= low,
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
