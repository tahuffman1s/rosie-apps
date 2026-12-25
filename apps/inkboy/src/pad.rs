//! The game screen: where the picture and the buttons are, which button a finger is on,
//! and the picture scaled up for the panel.
//!
//! The picture is five panel dots to one game dot. Greys the chosen panel mode cannot show
//! are made of a fixed pattern of the two nearest it can, so a part of the picture that
//! does not change in the game does not change on the panel either.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::Rect;

use crate::core::{H, W};
use crate::machine::button;
use crate::pixel;
use std::sync::OnceLock;
use tusche::{Pattern, Target};

/// Panel dots per game dot for the Game Boy's picture.
pub const SCALE: i32 = 5;
/// The console's front around the picture, on the 825 by 1200 screen: from the top edge
/// and side to side, with the game's label in the band above the picture.
pub const BEZEL: Rect = Rect::new(0, 0, 825, 884);
/// Where the picture is: room for the Game Boy's at five panel dots a game dot. A picture of
/// another size is placed in it by its [`View`].
pub const PICTURE: Rect = Rect::new(
    12,
    104,
    (W as i32 * SCALE) as u32,
    (H as i32 * SCALE) as u32,
);

/// The sizes of picture a machine can have: the Game Boy's, the Game Boy Advance's.
const SIZES: [(usize, usize); 2] = [(W, H), (240, 160)];

/// How a game's picture, `w` by `h` game dots, sits in [`PICTURE`]: as wide or as tall as
/// fits, each game dot `num / den` panel dots across (five for the Game Boy; ten for three
/// for the Advance, so its dots are three or four panel dots), the whole centred, white
/// around it as the margin is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub w: usize,
    pub h: usize,
    pub num: usize,
    pub den: usize,
    /// Where the picture starts in [`PICTURE`], and its size, in panel dots.
    pub x0: usize,
    pub y0: usize,
    pub pw: usize,
    pub ph: usize,
}

/// An Advance picture is shown sharp (the options' PICTURE): see [`View::sharp`].
static SHARP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The picture is painted in the panel's four quick greys (the options' MOVING IN), not
/// in black and white dots: the Game Boy's four shades come out flat.
static FOUR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_four(on: bool) {
    FOUR.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn four() -> bool {
    FOUR.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_sharp(on: bool) {
    SHARP.store(on, std::sync::atomic::Ordering::Relaxed);
}

impl View {
    /// A picture `w` by `h` as it is shown: as large as fits, or an Advance's sharp when
    /// that is chosen.
    pub fn of(w: usize, h: usize) -> View {
        if (w, h) == SIZES[1] && SHARP.load(std::sync::atomic::Ordering::Relaxed) {
            return View::sharp(w, h);
        }
        View::full(w, h)
    }

    /// A picture `w` by `h` at three panel dots a game dot, every game dot alike, in the
    /// middle of where it is when [`full`](Self::full) (black around it, as the glass is).
    pub fn sharp(w: usize, h: usize) -> View {
        let full = View::full(w, h);
        let (pw, ph) = (w * 3, h * 3);
        View {
            w,
            h,
            num: 3,
            den: 1,
            x0: full.x0 + (full.pw - pw) / 2,
            y0: full.y0 + (full.ph - ph) / 2,
            pw,
            ph,
        }
    }

    /// Whether each game dot is three panel dots: [`sharp`](Self::sharp).
    fn threes(&self) -> bool {
        self.num == 3 && self.den == 1
    }

    /// A picture `w` by `h`, as large as fits.
    pub fn full(w: usize, h: usize) -> View {
        let (aw, ah) = (PICTURE.w as usize, PICTURE.h as usize);
        let (num, den) = if aw * h <= ah * w { (aw, w) } else { (ah, h) };
        let g = gcd(num, den);
        let (num, den) = (num / g, den / g);
        let (pw, ph) = ((w * num).div_ceil(den), (h * num).div_ceil(den));
        // At the top, as a console's screen is, the room left over under it.
        View {
            w,
            h,
            num,
            den,
            x0: (aw - pw) / 2,
            y0: 0,
            pw,
            ph,
        }
    }

    /// The picture whose greys are `len` long: the Game Boy's unless another size has as
    /// many.
    pub fn for_len(len: usize) -> View {
        let (w, h) = SIZES
            .into_iter()
            .find(|(w, h)| w * h == len)
            .unwrap_or((W, H));
        View::of(w, h)
    }

    /// Whether `len` greys make a picture of a size a machine has.
    pub fn known(len: usize) -> bool {
        SIZES.iter().any(|(w, h)| w * h == len)
    }

    /// The game dots (from, to) that panel dots `from .. to` of [`PICTURE`] across show.
    pub fn dots_across(&self, from: usize, to: usize) -> (usize, usize) {
        self.span(from, to, self.x0, self.pw, self.w)
    }

    /// As [`dots_across`](Self::dots_across), down.
    pub fn dots_down(&self, from: usize, to: usize) -> (usize, usize) {
        self.span(from, to, self.y0, self.ph, self.h)
    }

    /// The game dot panel dot `p` (from the picture's edge) shows.
    #[inline]
    fn dot(&self, p: usize) -> usize {
        p * self.den / self.num
    }

    /// The game dots (from, to) of `n`, shown in `len` panel dots from `start`, that panel
    /// dots `from .. to` touch; empty when they show none.
    fn span(&self, from: usize, to: usize, start: usize, len: usize, n: usize) -> (usize, usize) {
        let (a, b) = (from.max(start), to.min(start + len));
        if a >= b {
            return (0, 0);
        }
        (self.dot(a - start), (self.dot(b - 1 - start) + 1).min(n))
    }
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The strip of the glass under the picture that holds the console's name.
const NAME_H: i32 = 52;

const DPAD_AT: (i32, i32) = (190, 1023);
/// How far from its middle the direction pad still answers, and the still spot in the middle.
const DPAD_REACH: i32 = 180;
const DPAD_REST: i32 = 24;
const ARM: i32 = 132;
const ARM_W: i32 = 88;
const A_AT: (i32, i32) = (680, 996);
const B_AT: (i32, i32) = (534, 1068);

/// The pad on the right and A and B on the left (the options' HAND), for the left hand.
static LEFTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_lefty(on: bool) {
    LEFTY.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// A place of the controls as the hand has them: mirrored for the left.
fn handed(at: (i32, i32)) -> (i32, i32) {
    if LEFTY.load(std::sync::atomic::Ordering::Relaxed) {
        (825 - at.0, at.1)
    } else {
        at
    }
}

/// Where the direction pad, A and B are.
fn dpad() -> (i32, i32) {
    handed(DPAD_AT)
}

fn a_at() -> (i32, i32) {
    handed(A_AT)
}

fn b_at() -> (i32, i32) {
    handed(B_AT)
}
const ROUND: i32 = 60;
const ROUND_REACH: i32 = 112;
/// How far a button stands off its shadow, and how far it goes down when pressed.
const LIFT: i32 = 8;
const PUSH: i32 = 6;
/// MENU: a small round key at the top of the controls, in the middle (on an Advance, just
/// under its controller's raised edge: see `menu_at`).
/// MENU, and beside it the screenshot key: the two together in the middle.
const MENU_AT: (i32, i32) = (412 - SHOT_DX / 2, 916);
const MENU_R: i32 = 24;
/// The screenshot key: beside MENU, as far again to the right.
const SHOT_DX: i32 = 66;
/// Rewind at the bottom left, fast forward at the bottom right.
const REW: Rect = Rect::new(20, 1140, 100, 50);
const FAST: Rect = Rect::new(705, 1140, 100, 50);
const SELECT: Rect = Rect::new(305, 1144, 104, 50);
const START: Rect = Rect::new(421, 1144, 104, 50);
/// The turbo toggles: chunky beans beside A and B (as a GameCube pad's X and Y beside its
/// A), between these distances from the button's middle (see `turbo_side`).
const TURBO_IN: i32 = 74;
const TURBO_OUT: i32 = 110;
/// How far round its button a bean reaches (degrees).
const TURBO_SPAN: f32 = 56.0;

/// Which console the front is: its name under the screen, and its buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    GameBoy,
    Color,
    /// With L and R, the glass close around the game's picture.
    Advance,
}

impl Look {
    pub fn advance(self) -> bool {
        self == Look::Advance
    }
}

/// The Game Boy Advance's shoulder buttons: tabs at the top of the controls, against the
/// sides, just under the console's front.
const L_KEY: Rect = Rect::new(0, 694, 150, 60);
const R_KEY: Rect = Rect::new(825 - 150, 694, 150, 60);
/// How thick a shoulder button's edge shows under its face, at rest and held.
const SHOULDER_EDGE: i32 = 16;
const SHOULDER_HELD: i32 = 6;

/// Where the buttons under the front are, on the Game Boy.
const CONTROLS: Rect = Rect::new(0, 884, 825, 316);

/// How far up the buttons are on a look: on the Advance, whose front is shorter, they are
/// in the middle of the controller between its shoulder buttons and its bottom.
fn rise(look: Look) -> i32 {
    if look == Look::Advance {
        72
    } else {
        0
    }
}

fn raised(r: Rect, look: Look) -> Rect {
    Rect::new(r.x, r.y - rise(look), r.w, r.h)
}

/// Draw with `f` some of the buttons, in `area` where they are on the Game Boy, into `c`
/// where they are on `look`; returns where that is. With `over`, only what `f` drew
/// (not the body's grey) is put on what is there.
fn at_controls(
    c: &mut Canvas,
    look: Look,
    area: Rect,
    over: bool,
    f: impl FnOnce(&mut Canvas),
) -> Rect {
    let up = rise(look);
    if up == 0 {
        f(c);
        return area;
    }
    let mut s = Canvas::new(c.width, c.height);
    let body = body();
    s.fill(body);
    f(&mut s);
    let w = c.width as usize;
    let (x0, x1) = (area.x as usize, area.right() as usize);
    for y in area.y..area.bottom() {
        let from = y as usize * w;
        let to = (y - up) as usize * w;
        if over {
            for x in x0..x1 {
                let p = s.pixels[from + x];
                if p != body {
                    c.pixels[to + x] = p;
                }
            }
        } else {
            c.pixels[to + x0..to + x1].copy_from_slice(&s.pixels[from + x0..from + x1]);
        }
    }
    raised(area, look)
}

/// Where the game's picture is on the screen: the whole of [`PICTURE`], or the Advance's
/// close glass around its own picture.
pub fn game_area(look: Look) -> Rect {
    if look == Look::Advance {
        let v = View::full(240, 160);
        Rect::new(
            PICTURE.x + v.x0 as i32,
            PICTURE.y + v.y0 as i32,
            v.pw as u32,
            v.ph as u32,
        )
    } else {
        PICTURE
    }
}

/// The lens the picture is under, for a look: dark, a margin above the picture (there is
/// little room at the sides) and the console's name below it.
fn glass(look: Look) -> Rect {
    let g = game_area(look);
    Rect::new(4, g.y - 8, 817, g.h + 8 + NAME_H as u32 + 4)
}

/// The band above the picture, inside the bezel: where the game's label is.
fn band(look: Look) -> Rect {
    Rect::new(BEZEL.x, BEZEL.y, BEZEL.w, (glass(look).y - BEZEL.y) as u32)
}

/// The console's front around the picture: from the top edge to under the glass.
pub fn bezel(look: Look) -> Rect {
    if look == Look::Advance {
        // Down to the glass's bottom: the shoulder buttons are right under it.
        let g = glass(look);
        Rect::new(BEZEL.x, BEZEL.y, BEZEL.w, (g.bottom() - BEZEL.y) as u32)
    } else {
        BEZEL
    }
}

/// The middle of the power light.
fn led_at(look: Look) -> (i32, i32) {
    let b = band(look);
    (BEZEL.x + 34, b.y + b.h as i32 - 30)
}

/// What a finger at some place means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Game buttons held (bits of [`button`]); may be none.
    Buttons(u16),
    Menu,
    /// The screenshot key.
    Shot,
    Fast,
    /// The rewind key.
    Rewind,
    /// The turbo toggle under A (`true`) or B.
    Turbo(bool),
    /// On the console's screen, this far from its top left corner (panel dots).
    Screen(i32, i32),
}

fn grown(r: Rect, by: i32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2 * by as u32, r.h + 2 * by as u32)
}

fn dist2(p: (i32, i32), x: i32, y: i32) -> i32 {
    (x - p.0).pow(2) + (y - p.1).pow(2)
}

/// A finger on the bottom row (rewind, SELECT, START, fast forward), at the screen's `x, y`.
fn bottom_hit(x: i32, y: i32, look: Look) -> Option<Hit> {
    [
        (FAST, 6, Hit::Fast),
        (REW, 6, Hit::Rewind),
        (SELECT, 10, Hit::Buttons(button::SELECT)),
        (START, 10, Hit::Buttons(button::START)),
    ]
    .into_iter()
    .find(|(r, by, _)| grown(bottom(*r, look), *by).contains(x, y))
    .map(|(_, _, h)| h)
}

pub fn hit(x: i32, y: i32, look: Look) -> Hit {
    // An Advance's shoulder buttons, under its front (not there while a menu shows).
    if look == Look::Advance {
        if grown(L_KEY, 10).contains(x, y) {
            return Hit::Buttons(button::L);
        }
        if grown(R_KEY, 10).contains(x, y) {
            return Hit::Buttons(button::R);
        }
    }
    // An Advance's MENU, just under its controller's edge, and its bottom row (not moved
    // with the rest).
    if look == Look::Advance {
        if on_shot(x, y, look) {
            return Hit::Shot;
        }
        if on_menu(x, y, look) {
            return Hit::Menu;
        }
        if let Some(h) = bottom_hit(x, y, look) {
            return h;
        }
    }
    // Under an Advance's front, its controller, the buttons higher up than on the Game Boy.
    let below = look == Look::Advance && y >= bezel(look).bottom();
    let y = if below { y + rise(look) } else { y };
    if !below && PICTURE.contains(x, y) {
        return Hit::Screen(x - PICTURE.x, y - PICTURE.y);
    }
    if look != Look::Advance && on_shot(x, y, look) {
        return Hit::Shot;
    }
    // The console's front around the picture opens the menu, as does MENU.
    if (!below && bezel(look).contains(x, y)) || (look != Look::Advance && on_menu(x, y, look)) {
        return Hit::Menu;
    }
    for (at, a) in [(a_at(), true), (b_at(), false)] {
        if on_turbo(at, x, y) {
            return Hit::Turbo(a);
        }
    }
    if look != Look::Advance {
        if let Some(h) = bottom_hit(x, y, look) {
            return h;
        }
    }
    let (da, db) = (dist2(a_at(), x, y), dist2(b_at(), x, y));
    if da.min(db) <= ROUND_REACH * ROUND_REACH {
        return Hit::Buttons(if da <= db { button::A } else { button::B });
    }
    let d = dist2(dpad(), x, y);
    if (DPAD_REST * DPAD_REST..=DPAD_REACH * DPAD_REACH).contains(&d) {
        let (dx, dy) = (x - dpad().0, y - dpad().1);
        let mut bits = 0;
        // Within about 22 degrees of an axis it is that direction alone; between, both.
        if dx.abs() * 12 >= dy.abs() * 5 {
            bits |= if dx > 0 { button::RIGHT } else { button::LEFT };
        }
        if dy.abs() * 12 >= dx.abs() * 5 {
            bits |= if dy > 0 { button::DOWN } else { button::UP };
        }
        return Hit::Buttons(bits);
    }
    Hit::Buttons(0)
}

/// The grey of a shadow, in black and white only: a fine checkerboard, so that a button
/// going down and up again is drawn exactly in the panel's quickest mode.
fn shade(c: &mut Canvas, r: Rect) {
    pixel::checker(c, r, 2, PAPER, INK);
}

/// How far a small key stands off its shadow.
const KEY_LIFT: i32 = 6;

/// A small key with a word on it, as the other buttons: a black pill standing on its
/// shadow, sunk onto it while it is held (or while it is on, for FAST).
fn key(c: &mut Canvas, r: Rect, s: &str, down: bool) {
    key_shaped(c, r, s, down, [true; 4], 2);
}

/// [`key`] with only the `corners` that are round (top left, top right, bottom right,
/// bottom left), its word `size` big.
pub fn key_shaped(c: &mut Canvas, r: Rect, s: &str, down: bool, corners: [bool; 4], size: i32) {
    let (face_grey, mark) = face_and_mark();
    let face = |dx: i32| {
        Rect::new(
            r.x + dx,
            r.y + dx,
            r.w - KEY_LIFT as u32,
            r.h - KEY_LIFT as u32,
        )
    };
    let round = |c: &mut Canvas, at: Rect, grey: Option<u8>| {
        let rad = (at.h as i32 / 2) & !3;
        let radii = corners.map(|on| if on { rad } else { 0 });
        match grey {
            Some(g) => plate(c, at, radii, 4, g),
            None => {
                // The shadow's pattern in the pill's shape.
                let mut mask = Canvas::new(at.w, at.h);
                mask.fill(PAPER);
                plate(&mut mask, Rect::new(0, 0, at.w, at.h), radii, 4, INK);
                for y in 0..at.h as i32 {
                    for x in 0..at.w as i32 {
                        if mask.pixels[(y * at.w as i32 + x) as usize] == INK {
                            let (px, py) = (at.x + x, at.y + y);
                            // The 2-dot checkerboard of `shade`, by place on the screen.
                            let dark = ((px - at.x) / 2 + (py - at.y) / 2) % 2 == 1;
                            c.pixels[(py * c.width as i32 + px) as usize] =
                                if dark { INK } else { PAPER };
                        }
                    }
                }
            }
        }
    };
    // The shadow where the key stands and where it goes down to, so that going down
    // uncovers only shadow (black and white), never the body's grey.
    round(c, face(0), None);
    round(c, face(KEY_LIFT), None);
    let at = face(if down { KEY_LIFT } else { 0 });
    round(c, at, Some(face_grey));
    pixel::mid_of(c, s, at, size, mark, true);
}

/// The Advance's shoulder buttons, those in `down` pressed, right under the glass.
fn draw_shoulders(c: &mut Canvas, down: u16) {
    shoulder(c, L_KEY, "L", down & button::L != 0, [0, 24, 16, 0]);
    shoulder(c, R_KEY, "R", down & button::R != 0, [24, 0, 0, 16]);
}

/// A shoulder button seen from above its edge, as the real ones stick out of the top of
/// the console: a white face, the black of its thickness under it. Held, the face goes
/// down over its edge. Only black and white change, so it may be drawn quickly.
fn shoulder(c: &mut Canvas, r: Rect, s: &str, down: bool, radii: [i32; 4]) {
    plate(c, r, radii, 4, INK);
    let edge = if down { SHOULDER_HELD } else { SHOULDER_EDGE };
    let face = Rect::new(
        r.x,
        r.bottom() - edge - (r.h as i32 - SHOULDER_EDGE),
        r.w,
        r.h - SHOULDER_EDGE as u32,
    );
    plate(c, face, radii.map(|v| v.min(face.h as i32 / 2)), 4, PAPER);
    // A line across the face, as the ridge of the real one.
    let y = face.y + face.h as i32 - 10;
    c.fill_rect(Rect::new(face.x + 16, y, face.w - 32, 2), INK);
    pixel::mid_of(
        c,
        s,
        Rect::new(face.x, face.y, face.w, face.h - 10),
        3,
        INK,
        true,
    );
}

/// MENU, pressed or not; returns its place.
/// The rewind key, pressed or not; returns its place.
pub fn draw_rewind_key(c: &mut Canvas, down: bool, look: Look) -> Rect {
    bottom_key_drawn(c, look, REW, "\u{25c0}\u{25c0}", down)
}

/// Where a key of the bottom row (rewind, SELECT, START, fast forward) is on a look: on an
/// Advance, at the bottom of its controller (above its edge), not moved up with the rest.
fn bottom(r: Rect, look: Look) -> Rect {
    if look == Look::Advance {
        Rect::new(r.x, r.y - 14, r.w, r.h)
    } else {
        r
    }
}

/// A key of the bottom row drawn where it is on a look; returns where.
fn bottom_key_drawn(c: &mut Canvas, look: Look, r: Rect, s: &str, down: bool) -> Rect {
    if look == Look::Advance {
        let at = bottom(r, look);
        key(c, at, s, down);
        return at;
    }
    at_controls(c, look, r, false, |c| key(c, r, s, down))
}

pub fn draw_menu(c: &mut Canvas, down: bool, look: Look) -> Rect {
    let r = menu_area(look);
    if look == Look::Advance {
        // On the raised controller's body, afresh.
        c.fill_rect(r, body());
        menu_key(c, menu_at(look), down);
        return r;
    }
    c.fill_rect(r, body());
    menu_key(c, MENU_AT, down);
    r
}

/// The screenshot key alone, up or down; returns its place.
pub fn draw_shot(c: &mut Canvas, down: bool, look: Look) -> Rect {
    let (x, y) = shot_at(look);
    let r = Rect::new(
        x - MENU_R,
        y - MENU_R,
        2 * MENU_R as u32 + 8,
        2 * MENU_R as u32 + 8,
    );
    c.fill_rect(r, body());
    shot_key(c, (x, y), down);
    r
}

/// Whether a finger at this place is on the MENU key itself (not on the picture).
pub fn on_menu_key(x: i32, y: i32, look: Look) -> bool {
    on_menu(x, y, look)
}

/// The "Fast" button alone (it changes while playing); returns its place. While fast
/// forward is on it stays down, with the speed on it.
pub fn draw_fast(c: &mut Canvas, on: bool, look: Look) -> Rect {
    bottom_key_drawn(c, look, FAST, "\u{25b6}\u{25b6}", on)
}

/// The turbo toggle under A (`a`) or B, on or off; returns its place.
pub fn draw_turbo(c: &mut Canvas, a: bool, on: bool, look: Look) -> Rect {
    let at = if a { a_at() } else { b_at() };
    let r = turbo_area(at);
    at_controls(c, look, r, false, |c| {
        // Afresh on the body: only where a bean or its shadow can be, as the button
        // above reaches into its square.
        let w = c.width as i32;
        for y in r.y.max(0)..r.bottom().min(c.height as i32) {
            for x in r.x.max(0)..r.right().min(w) {
                if [0, PUSH, LIFT].iter().any(|o| in_bean(at, *o, x, y)) {
                    c.pixels[(y * w + x) as usize] = body();
                }
            }
        }
        turbo_key(c, at, on);
    })
}

/// Where the turbo toggle of the button at `at` lies, as an angle round it (degrees, from
/// the right, down positive): A's up and to its right, B's up and to its left, as a
/// GameCube pad's X and Y beside its A.
fn turbo_side(at: (i32, i32)) -> f32 {
    // (Away from the other button: mirrored with them for the left hand.)
    let outer = if at.0 > 412 { -45.0 } else { -135.0 };
    let inner = if at.0 > 412 { -135.0 } else { -45.0 };
    if at == a_at() {
        outer
    } else {
        inner
    }
}

/// How far an angle is from another, either way round (degrees).
fn apart(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// Where the turbo toggle of the button at `at` is drawn: round the bean, its shadow and
/// its going down.
fn turbo_area(at: (i32, i32)) -> Rect {
    let side = turbo_side(at);
    let cap = (TURBO_OUT - TURBO_IN) as f32 / 2.0;
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for k in 0..=16 {
        let a = (side - TURBO_SPAN / 2.0 + TURBO_SPAN * k as f32 / 16.0).to_radians();
        for r in [TURBO_IN as f32 - cap, TURBO_OUT as f32 + cap] {
            let (x, y) = (at.0 as f32 + r * a.cos(), at.1 as f32 + r * a.sin());
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    let (x0, y0) = (x0 as i32 - 2, y0 as i32 - 2);
    Rect::new(
        x0,
        y0,
        (x1 as i32 - x0) as u32 + LIFT as u32 + 4,
        (y1 as i32 - y0) as u32 + LIFT as u32 + 4,
    )
}

/// Whether `x, y` is on the turbo toggle of the button at `at` (a little round it).
fn on_turbo(at: (i32, i32), x: i32, y: i32) -> bool {
    let (dx, dy) = ((x - at.0) as f32, (y - at.1) as f32);
    let d = (dx * dx + dy * dy).sqrt();
    let angle = dy.atan2(dx).to_degrees();
    (TURBO_IN as f32 - 2.0..=TURBO_OUT as f32 + 10.0).contains(&d)
        && apart(angle, turbo_side(at)) <= TURBO_SPAN / 2.0 + 10.0
}

/// Whether a dot is in the bean of the button at `at`, moved by `off`: the band between the
/// two distances over its angles, its ends round.
fn in_bean(at: (i32, i32), off: i32, x: i32, y: i32) -> bool {
    let (cx, cy) = ((at.0 + off) as f32, (at.1 + off) as f32);
    let (dx, dy) = (x as f32 - cx, y as f32 - cy);
    let d = (dx * dx + dy * dy).sqrt();
    let side = turbo_side(at);
    let (r0, r1) = (TURBO_IN as f32, TURBO_OUT as f32);
    if (r0..=r1).contains(&d) && apart(dy.atan2(dx).to_degrees(), side) <= TURBO_SPAN / 2.0 {
        return true;
    }
    let (mid, cap) = ((r0 + r1) / 2.0, (r1 - r0) / 2.0);
    [side - TURBO_SPAN / 2.0, side + TURBO_SPAN / 2.0]
        .iter()
        .any(|a| {
            let (ex, ey) = (
                cx + mid * a.to_radians().cos(),
                cy + mid * a.to_radians().sin(),
            );
            (x as f32 - ex).powi(2) + (y as f32 - ey).powi(2) <= cap * cap
        })
}

/// A turbo toggle: a chunky bean beside the button at `at`, a little apart from it,
/// standing on its shadow, as a GameCube pad's X and Y; black with a white T, as the other
/// buttons, and down while it is on.
fn turbo_key(c: &mut Canvas, at: (i32, i32), on: bool) {
    let r = turbo_area(at);
    let w = c.width as i32;
    let off = if on { PUSH } else { 0 };
    for y in r.y.max(0)..r.bottom().min(c.height as i32) {
        for x in r.x.max(0)..r.right().min(w) {
            let i = (y * w + x) as usize;
            if in_bean(at, off, x, y) {
                c.pixels[i] = INK;
            } else if in_bean(at, LIFT, x, y) || in_bean(at, 0, x, y) || in_bean(at, PUSH, x, y) {
                // The shadow: a fine checker of black and white.
                c.pixels[i] = if (x / 2 + y / 2) % 2 == 0 { PAPER } else { INK };
            }
        }
    }
    // A lightning bolt in its middle, small enough to stay inside the bean whatever way
    // the bean turns.
    let side = turbo_side(at).to_radians();
    let mid = (TURBO_IN + TURBO_OUT) as f32 / 2.0;
    let (tx, ty) = (
        (at.0 + off) as f32 + mid * side.cos(),
        (at.1 + off) as f32 + mid * side.sin(),
    );
    bolt(c, tx as i32 - 7, ty as i32 - 12, PAPER);
}

/// Where MENU's middle is on a look: on an Advance, just under its controller's raised
/// edge (where the screen's own place is, not moved up with the other buttons).
fn menu_at(look: Look) -> (i32, i32) {
    if look == Look::Advance {
        (MENU_AT.0, bezel(look).bottom() + 40 + 6 + MENU_R)
    } else {
        MENU_AT
    }
}

/// Where the screenshot key's middle is on a look: beside MENU.
fn shot_at(look: Look) -> (i32, i32) {
    let (x, y) = menu_at(look);
    (x + SHOT_DX, y)
}

fn on_shot(x: i32, y: i32, look: Look) -> bool {
    dist2(shot_at(look), x, y) <= (MENU_R + 8) * (MENU_R + 8)
}

/// The screenshot key: a small round key with a camera on it, standing on its shadow.
fn shot_key(c: &mut Canvas, (x, y): (i32, i32), down: bool) {
    for d in [0, PUSH / 2, PUSH] {
        disc_shade(c, x + d, y + d, MENU_R, 4);
    }
    let off = if down { PUSH } else { 0 };
    let (x, y) = (x + off, y + off);
    pixel::disc(c, x, y, MENU_R, 4, INK);
    // The camera: a body, the bump on top, and the lens.
    c.fill_rect(Rect::new(x - 13, y - 7, 26, 17), PAPER);
    c.fill_rect(Rect::new(x - 5, y - 11, 10, 4), PAPER);
    pixel::disc(c, x, y + 1, 7, 2, INK);
    pixel::disc(c, x, y + 1, 4, 2, PAPER);
    c.fill_rect(Rect::new(x + 7, y - 5, 3, 2), INK);
}

/// The square MENU is drawn in, with its shadow, on a look.
fn menu_area(look: Look) -> Rect {
    let (x, y) = menu_at(look);
    Rect::new(
        x - MENU_R,
        y - MENU_R,
        2 * MENU_R as u32 + 8,
        2 * MENU_R as u32 + 8,
    )
}

/// A lightning bolt 14 dots wide and 24 high, its top left at `x, y`.
fn bolt(c: &mut Canvas, x: i32, y: i32, grey: u8) {
    const SHAPE: [(f32, f32); 7] = [
        (8.0, 0.0),
        (1.0, 14.0),
        (6.5, 14.0),
        (4.0, 24.0),
        (13.0, 9.0),
        (7.5, 9.0),
        (11.0, 0.0),
    ];
    let w = c.width as i32;
    for dy in 0..24 {
        for dx in 0..14 {
            let (px, py) = (dx as f32 + 0.5, dy as f32 + 0.5);
            // Inside, by crossing the edges along the row.
            let mut inside = false;
            for k in 0..SHAPE.len() {
                let (ax, ay) = SHAPE[k];
                let (bx, by) = SHAPE[(k + 1) % SHAPE.len()];
                if (ay > py) != (by > py) && px < ax + (py - ay) * (bx - ax) / (by - ay) {
                    inside = !inside;
                }
            }
            let (cx, cy) = (x + dx, y + dy);
            if inside && cx >= 0 && cx < w && cy >= 0 && cy < c.height as i32 {
                c.pixels[(cy * w + cx) as usize] = grey;
            }
        }
    }
}

/// MENU: a small round key with three bars on it, standing on its shadow, at `(x, y)`.
fn menu_key(c: &mut Canvas, (x, y): (i32, i32), down: bool) {
    for d in [0, PUSH / 2, PUSH] {
        disc_shade(c, x + d, y + d, MENU_R, 4);
    }
    let off = if down { PUSH } else { 0 };
    pixel::disc(c, x + off, y + off, MENU_R, 4, INK);
    for k in -1..=1 {
        c.fill_rect(Rect::new(x + off - 11, y + off + k * 7 - 2, 22, 4), PAPER);
    }
}

/// Whether a finger at this place (the screen's) is on MENU (a little round it).
fn on_menu(x: i32, y: i32, look: Look) -> bool {
    dist2(menu_at(look), x, y) <= (MENU_R + 12) * (MENU_R + 12)
}

/// A box with corners rounded in steps of `step` dots: radii top left, top right, bottom
/// right, bottom left.
fn plate(c: &mut Canvas, r: Rect, radii: [i32; 4], step: i32, grey: u8) {
    // How far in a corner of radius `rad` is, `d` dots from the edge.
    let inset = |rad: i32, d: i32| -> i32 {
        if rad <= 0 || d >= rad {
            return 0;
        }
        let off = (rad - d) as f32 - step as f32 / 2.0;
        let x = rad as f32 - ((rad * rad) as f32 - off * off).max(0.0).sqrt();
        ((x / step as f32).round() as i32) * step
    };
    let mut y = r.y;
    while y < r.bottom() {
        let (top, bottom) = (y - r.y, r.bottom() - y - step);
        let left = inset(radii[0], top).max(inset(radii[3], bottom));
        let right = inset(radii[1], top).max(inset(radii[2], bottom));
        let h = step.min(r.bottom() - y);
        c.fill_rect(
            Rect::new(
                r.x + left,
                y,
                (r.w as i32 - left - right).max(0) as u32,
                h as u32,
            ),
            grey,
        );
        y += step;
    }
}

/// The console's front around the picture, the same for every game: the first console's
/// grey, square but for its round bottom right corner, with two lines across the top. The
/// label in the band above the picture shows the game's art, or its name.
fn draw_bezel(c: &mut Canvas, look: Look) {
    // Square at the top, where it meets the edge of the screen.
    plate(c, bezel(look), [0, 0, 40, 8], 4, body());
    let (lx, ly) = led_at(look);
    // Two lines across the top, from beside the power light, level with it.
    let left = lx + 24 + pixel::width_of("POWER", 2, true) + 20;
    let right = BEZEL.right() - 20;
    for (dy, grey) in [(-8, INK), (4, LINE)] {
        c.fill_rect(Rect::new(left, ly + dy, (right - left) as u32, 4), grey);
    }
    // The power light, at the left of the band, in a white ring, and its word in white
    // beside it.
    pixel::disc(c, lx, ly, 16, 4, PAPER);
    draw_led_at(c, Led::On, look);
    pixel::text_of(c, "POWER", lx + 24, ly - 7, 2, PAPER, true);
    // The glass around the picture.
    // The lens: dark around the picture, as the real ones are.
    pixel::frame(c, glass(look), 4, INK, INK);
    draw_console_name(c, look);
}

/// How the power light is lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Led {
    Off,
    Dim,
    On,
}

/// The power light alone; returns its place (black and white only, in its white ring).
pub fn draw_led(c: &mut Canvas, led: Led, look: Look) -> Rect {
    draw_led_at(c, led, look)
}

fn draw_led_at(c: &mut Canvas, led: Led, look: Look) -> Rect {
    let (lx, ly) = led_at(look);
    let r = Rect::new(lx - 12, ly - 12, 24, 24);
    pixel::disc(c, lx, ly, 12, 4, PAPER);
    match led {
        Led::Off => {
            pixel::disc(c, lx, ly, 12, 4, INK);
            pixel::disc(c, lx, ly, 8, 4, PAPER);
        }
        Led::Dim => {
            pixel::disc(c, lx, ly, 12, 4, INK);
            pixel::checker(c, Rect::new(lx - 8, ly - 8, 16, 16), 4, PAPER, INK);
        }
        Led::On => {
            pixel::disc(c, lx, ly, 12, 4, INK);
            c.fill_rect(Rect::new(lx - 6, ly - 8, 4, 4), PAPER);
        }
    }
    r
}

/// Everything on the game screen but the picture: the front of a console.
pub fn draw_frame(c: &mut Canvas, look: Look, fast: bool, turbo: [bool; 2]) {
    // The console's body, from edge to edge, the buttons on it.
    c.fill(body());
    draw_bezel(c, look);
    draw_controls(c, 0, fast, turbo, look);
}

/// The Advance's controller: a raised part of the body from under the glass to the
/// bottom, lit from above. A bright rim along its top and left, a dark one along its right
/// and bottom, a shadow cast on it by the glass, and its top shaded off where it curves.
fn draw_controller(c: &mut Canvas, top: i32) {
    let (w, h) = (c.width as i32, c.height as i32);
    // The shadow of the glass, then the lit rim, then the curve down to the body's grey.
    c.fill_rect(Rect::new(0, top, w as u32, 6), INK);
    c.fill_rect(Rect::new(0, top + 6, w as u32, 4), PAPER);
    c.fill_rect(Rect::new(0, top + 10, w as u32, 6), LINE);
    pixel::checker(c, Rect::new(0, top + 16, w as u32, 10), 2, LINE, body());
    pixel::checker(c, Rect::new(0, top + 26, w as u32, 14), 2, INK_3, body());
    // The sides: lit on the left, in shade on the right, and the shaded underside.
    c.fill_rect(Rect::new(0, top + 10, 4, (h - top - 10) as u32), LINE);
    pixel::checker(
        c,
        Rect::new(4, top + 16, 6, (h - top - 16) as u32),
        2,
        LINE,
        body(),
    );
    c.fill_rect(Rect::new(w - 6, top + 10, 6, (h - top - 10) as u32), INK);
    pixel::checker(
        c,
        Rect::new(w - 14, top + 10, 8, (h - top - 10) as u32),
        2,
        INK,
        body(),
    );
    c.fill_rect(Rect::new(0, h - 6, w as u32, 6), INK);
    pixel::checker(c, Rect::new(6, h - 14, (w - 20) as u32, 8), 2, INK, body());
}

/// The greys the console's body can have (the options' SHELL): the first console's, a
/// silver one and a charcoal one. Each is a grey nothing else on the front has, so what
/// is drawn on the body can be told from it.
pub const SHELLS: [u8; 3] = [INK_2, 136, 40];

static SHELL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_shell(n: u8) {
    SHELL.store(n, std::sync::atomic::Ordering::Relaxed);
}

/// The grey of the console's body.
fn body() -> u8 {
    SHELLS[(SHELL.load(std::sync::atomic::Ordering::Relaxed) as usize).min(SHELLS.len() - 1)]
}

/// The frame around a sharp picture (the options' FRAME): none, checks, stars, waves,
/// the player's own.
static FRAME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The player's own frame: [`DOODLE_W`] by [`DOODLE_H`] squares of [`DOODLE`] panel dots,
/// over the Advance's screen; a square not 0 is white.
pub const DOODLE: usize = 8;
pub const DOODLE_W: usize = 100;
pub const DOODLE_H: usize = 67;
static DRAWN: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());

pub fn set_frame(n: u8) {
    FRAME.store(n, std::sync::atomic::Ordering::Relaxed);
}

pub fn set_doodle(squares: &[u8]) {
    *DRAWN.lock().unwrap() = squares.to_vec();
}

/// Whether the frame `kind` is white at a panel dot of [`PICTURE`], `top` the first row
/// of it that an Advance's screen shows.
fn frame_dot(kind: u8, x: usize, y: usize, top: usize, drawn: &[u8]) -> bool {
    match kind {
        // Checks, eight dots a square.
        1 => (x / 8 + y / 8) % 2 == 0,
        // Stars: a small one every 40 dots, every other row of them moved over.
        2 => {
            let row = y / 40;
            let (u, v) = (((x + row % 2 * 20) % 40) as i32 - 20, (y % 40) as i32 - 20);
            let (a, b) = (u.abs(), v.abs());
            (a <= 1 && b <= 7) || (b <= 1 && a <= 7) || (a <= 3 && b <= 3)
        }
        // Waves: a line every 16 dots that goes up and down.
        3 => {
            let m = x % 48;
            let lift = if m < 24 { m } else { 48 - m } / 3;
            (y + lift) % 16 < 3
        }
        4 => {
            let (cx, cy) = (x / DOODLE, y.saturating_sub(top) / DOODLE);
            y >= top
                && cx < DOODLE_W
                && cy < DOODLE_H
                && drawn.get(cy * DOODLE_W + cx).is_some_and(|s| *s != 0)
        }
        _ => false,
    }
}

/// The buttons' faces and the marks on them: black ones with white marks.
fn face_and_mark() -> (u8, u8) {
    (INK, PAPER)
}

/// The console's name on the lens under the picture, as the real ones have theirs: "INKBOY"
/// in light slanted letters, for a colour game "COLOR" after it in round letters, each its
/// own grey and at its own height, and for an Advance game "ADVANCE" in bold white.
fn draw_console_name(c: &mut Canvas, look: Look) {
    let color = look == Look::Color;
    // Two kinds of letter, as on the real one: the name plain and leaning forward, "COLOR"
    // round and puffed up.
    let size = 5;
    let under = game_area(look).bottom();
    let y = under + (NAME_H - 7 * size) / 2;
    let gap = 3 * size;
    let first = pixel::width_of("INKBOY", size, false) + 7 * size / 3;
    let letters: Vec<String> = "COLOR".chars().map(|ch| ch.to_string()).collect();
    let (bsize, puff) = (4, 2);
    let bubble_w = |l: &str| pixel::width_of(l, bsize, false) + 2 * puff;
    let second = match look {
        Look::Color => gap + letters.iter().map(|l| bubble_w(l) - 2).sum::<i32>(),
        Look::Advance => gap + pixel::width_of("ADVANCE", size, true),
        Look::GameBoy => 0,
    };
    let x = PICTURE.x + (PICTURE.w as i32 - first - second) / 2;
    pixel::slanted(c, "INKBOY", x, y, size, LINE, false);
    if look.advance() {
        pixel::slanted(c, "ADVANCE", x + first + gap, y, size, PAPER, true);
    }
    if color {
        let mut lx = x + first + gap;
        let top = under + (NAME_H - 7 * bsize - 2 * puff) / 2;
        for (i, l) in letters.iter().enumerate() {
            let ly = top + [2, -1, 2, -1, 2][i];
            let grey = [PAPER, LINE, PAPER, LINE, PAPER][i];
            pixel::bubble(c, l, lx, ly, bsize, puff, INK, grey);
            lx += bubble_w(l) - 2;
        }
    }
}

/// The buttons, those in `down` pressed: sunk onto their shadows.
pub fn draw_controls(c: &mut Canvas, down: u16, fast: bool, turbo: [bool; 2], look: Look) {
    if look == Look::Advance {
        // The raised controller afresh, the buttons on it.
        draw_controller(c, bezel(look).bottom());
    }
    let gb = look != Look::Advance;
    at_controls(c, look, CONTROLS, true, |c| {
        draw_buttons(c, down, fast, turbo, gb)
    });
    if !gb {
        draw_shoulders(c, down);
        menu_key(c, menu_at(look), false);
        shot_key(c, shot_at(look), false);
        draw_bottom_row(c, down, fast, look);
    }
}

/// The bottom row: rewind, SELECT, START and fast forward, where they are on a look.
fn draw_bottom_row(c: &mut Canvas, down: u16, fast: bool, look: Look) {
    key(c, bottom(REW, look), "\u{25c0}\u{25c0}", false);
    key(
        c,
        bottom(SELECT, look),
        "SELECT",
        down & button::SELECT != 0,
    );
    key(c, bottom(START, look), "START", down & button::START != 0);
    key(c, bottom(FAST, look), "\u{25b6}\u{25b6}", fast);
}

/// The buttons the Game Boy has, where it has them.
/// `gb`: MENU and the bottom row among them (an Advance's are drawn apart, see `menu_at`
/// and `bottom`).
fn draw_buttons(c: &mut Canvas, down: u16, fast: bool, turbo: [bool; 2], gb: bool) {
    let (face, mark) = face_and_mark();
    if gb {
        menu_key(c, MENU_AT, false);
        shot_key(c, shot_at(Look::GameBoy), false);
        draw_bottom_row(c, down, fast, Look::GameBoy);
    }

    // The direction pad: a cross of square dots with a pointer on each arm, standing on
    // its shadow. Held, it tips towards the shadow, and the arms held turn grey.
    let dirs = down & 0x0F;
    let (x, y) = dpad();
    let across = |dx: i32, dy: i32| {
        Rect::new(
            x - ARM + dx,
            y - ARM_W / 2 + dy,
            2 * ARM as u32,
            ARM_W as u32,
        )
    };
    let along = |dx: i32, dy: i32| {
        Rect::new(
            x - ARM_W / 2 + dx,
            y - ARM + dy,
            ARM_W as u32,
            2 * ARM as u32,
        )
    };
    // The shadow, its stepped corners as the cross's own: under where the pad stands, and
    // where it tips to, so that tipping uncovers only shadow.
    for r in [
        across(0, 0),
        along(0, 0),
        across(LIFT, LIFT),
        along(LIFT, LIFT),
    ] {
        shade(c, Rect::new(r.x + 8, r.y, r.w - 16, r.h));
        shade(c, Rect::new(r.x, r.y + 8, r.w, r.h - 16));
    }
    let tip = if dirs != 0 { PUSH / 2 } else { 0 };
    pixel::block(c, across(tip, tip), 8, face);
    pixel::block(c, along(tip, tip), 8, face);
    let (x, y) = (x + tip, y + tip);
    for (bit, dx, dy) in [
        (button::RIGHT, 1, 0),
        (button::LEFT, -1, 0),
        (button::DOWN, 0, 1),
        (button::UP, 0, -1),
    ] {
        if dirs & bit != 0 {
            // The outer half of the arm, inside its edge.
            let half = ARM - ARM_W / 2;
            let r = if dx != 0 {
                let x0 = if dx > 0 { x + ARM_W / 2 } else { x - ARM + 8 };
                Rect::new(
                    x0,
                    y - ARM_W / 2 + 8,
                    (half - 8) as u32,
                    (ARM_W - 16) as u32,
                )
            } else {
                let y0 = if dy > 0 { y + ARM_W / 2 } else { y - ARM + 8 };
                Rect::new(
                    x - ARM_W / 2 + 8,
                    y0,
                    (ARM_W - 16) as u32,
                    (half - 8) as u32,
                )
            };
            shade(c, r);
        }
        // A pointer of five steps, widest towards the middle.
        let (tx, ty) = (x + dx * (ARM - 26), y + dy * (ARM - 26));
        for step in 0..5 {
            let half = (5 - step) * 6;
            let along = (step - 2) * 6;
            let r = if dx != 0 {
                Rect::new(tx + dx * along - 3, ty - half, 6, 2 * half as u32)
            } else {
                Rect::new(tx - half, ty + dy * along - 3, 2 * half as u32, 6)
            };
            c.fill_rect(r, mark);
        }
    }
    pixel::checker(c, Rect::new(x - 16, y - 16, 32, 32), 8, INK, PAPER);

    for (at, name, bit) in [(a_at(), "A", button::A), (b_at(), "B", button::B)] {
        let pushed = down & bit != 0;
        for d in [0, PUSH / 2, PUSH, LIFT] {
            disc_shade(c, at.0 + d, at.1 + d, ROUND, 8);
        }
        let off = if pushed { PUSH } else { 0 };
        pixel::disc(c, at.0 + off, at.1 + off, ROUND, 8, face);
        let side = 2 * ROUND as u32;
        pixel::mid_of(
            c,
            name,
            Rect::new(at.0 - ROUND + off, at.1 - ROUND + off, side, side),
            7,
            mark,
            true,
        );
    }
    // Over A's and B's shadows.
    turbo_key(c, a_at(), turbo[0]);
    turbo_key(c, b_at(), turbo[1]);
}

/// [`pixel::disc`] in the shadow's pattern.
fn disc_shade(c: &mut Canvas, cx: i32, cy: i32, radius: i32, cell: i32) {
    let n = radius / cell;
    for row in -n..n {
        let my = row * cell + cell / 2;
        let half =
            (((radius * radius - my * my).max(0) as f32).sqrt() / cell as f32).round() as i32;
        if half > 0 {
            shade(
                c,
                Rect::new(
                    cx - half * cell,
                    cy + row * cell,
                    (2 * half * cell) as u32,
                    cell as u32,
                ),
            );
        }
    }
}

/// The parts of the screen that change when the buttons held go from `was` to `now`.
pub fn pressed_areas(was: u16, now: u16, look: Look) -> Vec<Rect> {
    let changed = was ^ now;
    let mut out = Vec::new();
    if changed & 0x0F != 0 {
        let reach = ARM + LIFT;
        out.push(Rect::new(
            dpad().0 - ARM,
            dpad().1 - ARM,
            (ARM + reach) as u32,
            (ARM + reach) as u32,
        ));
    }
    for (bit, at) in [(button::A, a_at()), (button::B, b_at())] {
        if changed & bit != 0 {
            let side = (2 * ROUND + LIFT.max(PUSH)) as u32;
            out.push(Rect::new(at.0 - ROUND, at.1 - ROUND, side, side));
        }
    }
    let mut out: Vec<Rect> = out.into_iter().map(|r| raised(r, look)).collect();
    for (bit, r) in [(button::SELECT, SELECT), (button::START, START)] {
        if changed & bit != 0 {
            out.push(bottom(r, look));
        }
    }
    if look == Look::Advance {
        for (bit, r) in [(button::L, L_KEY), (button::R, R_KEY)] {
            if changed & bit != 0 {
                out.push(r);
            }
        }
    }
    out
}

/// Paint the part `rect` of [`PICTURE`] (screen dots) from the picture `grey` (white 255)
/// into the screen `pixels` (`width` across), in black and white. Each game dot is a fixed
/// pattern of panel dots for its grey: a game dot looks the same wherever it is, and its
/// edges stay sharp.
pub fn paint(pixels: &mut [u8], width: usize, grey: &[u8], rect: Rect) {
    let r = rect.intersect(&PICTURE);
    let at = (
        (r.x - PICTURE.x) as usize,
        (r.y - PICTURE.y) as usize,
        r.w as usize,
        r.h as usize,
    );
    paint_at(
        pixels,
        width,
        (PICTURE.x as usize, PICTURE.y as usize),
        grey,
        at,
    );
}

/// The patterns a game dot's grey is shown as (Tusche's): the 5 by 5 one whose dots are
/// spread as evenly as can be, also across neighbouring game dots (each game dot has the
/// same pattern, so it tiles), with 25 dots to a Game Boy dot; and the 3 by 3 one of a
/// sharp Advance dot, from the middle out, so a grey dot is a mark in its own square and
/// its neighbours' marks stand in a grid with it.
fn patterns() -> &'static (Pattern, Pattern) {
    static PATTERNS: OnceLock<(Pattern, Pattern)> = OnceLock::new();
    PATTERNS.get_or_init(|| (Pattern::spread5(), Pattern::centre3()))
}

/// [`paint`] into pixels whose picture starts at `origin`: panel dots `(x, y, w, h)` of
/// the picture's area.
///
/// - The Game Boy's: five panel dots a game dot, a whole pattern each.
/// - Sharp: three panel dots a game dot, each game dot its own pattern for its grey,
///   black around the picture.
/// - Any other: each panel dot black where the Game Boy's pattern for its game dot's grey
///   is, the patterns laid on the panel as the Game Boy's are, so the greys look the
///   same; white around the picture.
pub fn paint_at(
    pixels: &mut [u8],
    width: usize,
    origin: (usize, usize),
    grey: &[u8],
    area: (usize, usize, usize, usize),
) {
    let v = View::for_len(grey.len());
    let view = tusche::View {
        w: v.w,
        h: v.h,
        num: v.num,
        den: v.den,
        phase: 0,
        x0: v.x0,
        y0: v.y0,
        pw: v.pw,
        ph: v.ph,
    };
    let (spread, centre) = patterns();
    let mut target = Target {
        pixels,
        stride: width,
        origin,
    };
    let levels = if four() { 4 } else { 2 };
    if v.threes() {
        // The pattern is the game dot's own: it lies from the picture's corner.
        tusche::paint_levels(
            &mut target,
            grey,
            &view,
            centre,
            (v.x0, v.y0),
            area,
            0,
            levels,
        );
        // The frame: the black around the picture, dressed.
        let kind = FRAME.load(std::sync::atomic::Ordering::Relaxed);
        if kind != 0 {
            let drawn = DRAWN.lock().unwrap();
            let top = View::full(240, 160).y0;
            let (ax, ay, aw, ah) = area;
            for y in ay..ay + ah {
                let inside_y = y >= v.y0 && y < v.y0 + v.ph;
                let row = (origin.1 + y) * width + origin.0;
                for x in ax..ax + aw {
                    if inside_y && x >= v.x0 && x < v.x0 + v.pw {
                        continue;
                    }
                    if frame_dot(kind, x, y, top, &drawn) {
                        if let Some(p) = target.pixels.get_mut(row + x) {
                            *p = 255;
                        }
                    }
                }
            }
        }
    } else {
        tusche::paint_levels(&mut target, grey, &view, spread, (0, 0), area, 255, levels);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With `INKBOY_PICTURE_TIME`: how long an Advance picture takes to put on the screen
    /// as dots, tile by tile as the sender asks for them.
    #[test]
    fn how_long_a_picture_takes_as_dots() {
        if std::env::var_os("INKBOY_PICTURE_TIME").is_none() {
            return;
        }
        let grey: Vec<u8> = (0..240 * 160).map(|i| (i * 7 % 256) as u8).collect();
        let (w, h) = (825usize, 1200usize);
        let mut pixels = vec![0u8; w * h];
        let area = game_area(Look::Advance);
        let n = 300;
        let t = std::time::Instant::now();
        for _ in 0..n {
            let mut y = area.y;
            while y < area.bottom() {
                let mut x = area.x;
                while x < area.right() {
                    let r = Rect::new(x, y, 40, 40).intersect(&area);
                    paint(&mut pixels, w, &grey, r);
                    x += 40;
                }
                y += 40;
            }
        }
        eprintln!(
            "a picture as dots: {:.0} us",
            t.elapsed().as_secs_f64() * 1e6 / n as f64
        );
        let t = std::time::Instant::now();
        for _ in 0..n {
            paint(&mut pixels, w, &grey, area);
        }
        eprintln!(
            "in one piece: {:.0} us",
            t.elapsed().as_secs_f64() * 1e6 / n as f64
        );
    }

    // The picture's patterns as they were before Tusche had them: what it is checked against.
    /// The order in which the 25 panel dots of one game dot turn black as its grey darkens:
    /// spread as evenly as can be, also across neighbouring game dots (each game dot has the
    /// same pattern, so it tiles). Found by placing each next dot in the biggest gap.
    const DITHER: [[u8; 5]; 5] = [
        [10, 21, 4, 23, 1],
        [6, 16, 8, 12, 20],
        [13, 24, 0, 17, 3],
        [5, 11, 19, 9, 22],
        [18, 2, 15, 7, 14],
    ];

    /// For each count of black panel dots (0 to 25), the five rows of a game dot.
    const PATTERNS: [[[u8; 5]; 5]; 26] = {
        let mut out = [[[255u8; 5]; 5]; 26];
        let mut n = 0;
        while n < 26 {
            let mut y = 0;
            while y < 5 {
                let mut x = 0;
                while x < 5 {
                    if (DITHER[y][x] as usize) < n {
                        out[n][y][x] = 0;
                    }
                    x += 1;
                }
                y += 1;
            }
            n += 1;
        }
        out
    };

    /// How many of a sharp game dot's 9 panel dots are black for a grey (white 255).
    fn blacks3(grey: u8) -> u8 {
        (((255 - grey as usize) * 9 + 127) / 255) as u8
    }

    /// How many of a game dot's 25 panel dots are black for a grey (white 255).
    fn blacks(grey: u8) -> usize {
        ((255 - grey as usize) * 25 + 127) / 255
    }

    /// [`paint_at`] as it is said: each panel dot asked which game dot it shows.
    fn paint_plainly(
        pixels: &mut [u8],
        width: usize,
        grey: &[u8],
        (ax, ay, aw, ah): (usize, usize, usize, usize),
    ) {
        let v = View::for_len(grey.len());
        for py in ay..ay + ah {
            for px in ax..ax + aw {
                let inside = (v.x0..v.x0 + v.pw).contains(&px) && (v.y0..v.y0 + v.ph).contains(&py);
                let black = inside && {
                    let g = grey[v.dot(py - v.y0) * v.w + v.dot(px - v.x0)];
                    (DITHER[py % 5][px % 5] as usize) < blacks(g)
                };
                pixels[py * width + px] = if black { 0 } else { 255 };
            }
        }
    }

    #[test]
    fn a_sharp_advance_picture_has_every_game_dot_alike() {
        let v = View::sharp(240, 160);
        assert_eq!((v.pw, v.ph, v.x0, v.y0), (720, 480, 40, 27));
        // The dots a panel span touches, for the tiles that are sent.
        assert_eq!(v.dots_across(0, 40), (0, 0));
        assert_eq!(v.dots_across(40, 80), (0, 14));
        assert_eq!(v.dots_down(480, 520), (151, 160));
        // Eight greys make eight patterns, black to white.
        let mut counts: Vec<u8> = (0..8).map(|g| blacks3((g * 255 / 7) as u8)).collect();
        counts.dedup();
        assert_eq!(counts, [9, 8, 6, 5, 4, 3, 1, 0]);
    }

    #[test]
    fn an_advance_picture_is_painted_dot_for_dot_as_said() {
        // Greys of every kind, by a small generator.
        let mut seed = 0x2545_F491u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let grey: Vec<u8> = (0..240 * 160)
            .map(|_| [0, 85, 170, 255, 128, 40][next() as usize % 6])
            .collect();
        let (w, h) = (PICTURE.w as usize, PICTURE.h as usize);
        let areas = [
            (0, 0, w, h),
            (40, 80, 40, 40),
            (760, 520, 40, 40),
            (3, 7, 11, 13),
            (0, 500, 800, 220),
            (797, 0, 3, 720),
        ];
        for area in areas {
            let (mut a, mut b) = (vec![7u8; w * h], vec![7u8; w * h]);
            paint_at(&mut a, w, (0, 0), &grey, area);
            paint_plainly(&mut b, w, &grey, area);
            assert!(a == b, "{area:?}");
        }
    }

    #[test]
    fn fingers_find_their_buttons() {
        assert_eq!(hit(400, 400, Look::GameBoy), Hit::Screen(388, 296));
        assert_eq!(
            hit(400, 70, Look::GameBoy),
            Hit::Menu,
            "the front above the screen"
        );
        assert_eq!(hit(379, 916, Look::GameBoy), Hit::Menu);
        assert_eq!(hit(445, 916, Look::GameBoy), Hit::Shot);
        let (mx, my) = menu_at(Look::Advance);
        assert_eq!(hit(mx + SHOT_DX, my, Look::Advance), Hit::Shot);
        assert_eq!(hit(mx, my, Look::Advance), Hit::Menu);
        assert_eq!(hit(750, 1165, Look::GameBoy), Hit::Fast);
        assert_eq!(hit(70, 1165, Look::GameBoy), Hit::Rewind);
        assert_eq!(hit(745, 931, Look::GameBoy), Hit::Turbo(true));
        assert_eq!(hit(469, 1003, Look::GameBoy), Hit::Turbo(false));
        assert_eq!(hit(712, 948, Look::GameBoy), Hit::Buttons(button::A));
        assert_eq!(hit(566, 1048, Look::GameBoy), Hit::Buttons(button::B));
        assert_eq!(hit(470, 1148, Look::GameBoy), Hit::Buttons(button::START));
        assert_eq!(hit(350, 1148, Look::GameBoy), Hit::Buttons(button::SELECT));
        assert_eq!(hit(290, 995, Look::GameBoy), Hit::Buttons(button::RIGHT));
        assert_eq!(hit(90, 1008, Look::GameBoy), Hit::Buttons(button::LEFT));
        assert_eq!(hit(195, 900, Look::GameBoy), Hit::Buttons(button::UP));
        assert_eq!(hit(190, 1100, Look::GameBoy), Hit::Buttons(button::DOWN));
        assert_eq!(
            hit(270, 923, Look::GameBoy),
            Hit::Buttons(button::UP | button::RIGHT)
        );
        assert_eq!(hit(190, 1003, Look::GameBoy), Hit::Buttons(0));
        assert_eq!(hit(650, 1190, Look::GameBoy), Hit::Buttons(0));
        // On the Advance, L and R are tabs under the glass; while a menu shows, the glass
        // is there instead.
        assert_eq!(hit(40, 720, Look::Advance), Hit::Buttons(button::L));
        assert_eq!(hit(780, 720, Look::Advance), Hit::Buttons(button::R));
        assert_eq!(hit(400, 70, Look::Advance), Hit::Menu);
        assert_eq!(hit(712, 896, Look::Advance), Hit::Buttons(button::A));
    }

    #[test]
    fn a_grey_is_a_steady_pattern_and_only_what_changed_is_painted() {
        let mut grey = vec![255u8; W * H];
        let mut px = vec![7u8; 825 * 1200];
        paint(&mut px, 825, &grey, PICTURE);
        assert!(px[PICTURE.y as usize * 825 + PICTURE.x as usize..][..800]
            .iter()
            .all(|p| *p == 255));
        assert_eq!(px[(PICTURE.y as usize - 1) * 825 + 20], 7);

        // The four shades of the Game Boy: none, a third, two thirds and all of the dots.
        assert_eq!([255, 170, 85, 0].map(blacks), [0, 8, 17, 25]);
        // Every count from none to all is a different pattern, each adding one dot.
        for n in 0..25 {
            let dark = |n: usize| PATTERNS[n].iter().flatten().filter(|p| **p == 0).count();
            assert_eq!((dark(n), dark(n + 1)), (n, n + 1));
        }

        // Mid grey: half the dots black.
        for y in 10..12 {
            for x in 30..33 {
                grey[y * W + x] = 128;
            }
        }
        let r = Rect::new(PICTURE.x + 150, PICTURE.y + 50, 15, 10);
        paint(&mut px, 825, &grey, r);
        let mut black = 0;
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                let p = px[y as usize * 825 + x as usize];
                assert!(p == 0 || p == 255);
                black += (p == 0) as u32;
            }
        }
        assert_eq!(black, 12 * 6, "12 of 25 dots in each of 6 game dots");
        // A game dot is the same pattern wherever it is.
        let at = |gx: usize, gy: usize| -> Vec<u8> {
            (0..5)
                .flat_map(|sub| {
                    let o = (PICTURE.y as usize + gy * 5 + sub) * 825 + PICTURE.x as usize + gx * 5;
                    px[o..o + 5].to_vec()
                })
                .collect()
        };
        assert_eq!(at(30, 10), at(32, 11));
    }

    #[test]
    fn a_wider_picture_fills_the_width_on_white() {
        let v = View::of(240, 160);
        // Ten panel dots for three game dots: 800 across, 534 down, at the top.
        assert_eq!(
            v,
            View {
                w: 240,
                h: 160,
                num: 10,
                den: 3,
                x0: 0,
                y0: 0,
                pw: 800,
                ph: 534
            }
        );
        assert_eq!(View::for_len(240 * 160), v);
        assert_eq!(View::for_len(W * H), View::of(W, H));
        assert_eq!(
            View::of(W, H),
            View {
                w: W,
                h: H,
                num: 5,
                den: 1,
                x0: 0,
                y0: 0,
                pw: 800,
                ph: 720
            }
        );
        // A tile of 40 panel dots shows the game dots it touches; the white around none.
        assert_eq!(v.dots_across(0, 40), (0, 12));
        assert_eq!(v.dots_across(40, 80), (12, 24));
        assert_eq!(v.dots_across(760, 800), (228, 240));
        assert_eq!(v.dots_down(0, 40), (0, 12));
        assert_eq!(v.dots_down(520, 560), (156, 160));
        assert_eq!(v.dots_down(560, 600), (0, 0));
        assert_eq!(View::of(W, H).dots_across(40, 80), (8, 16));

        let mut grey = vec![255u8; 240 * 160];
        grey[0] = 0;
        let mut px = vec![7u8; 825 * 1200];
        paint(&mut px, 825, &grey, PICTURE);
        let at = |x: usize, y: usize| px[(PICTURE.y as usize + y) * 825 + PICTURE.x as usize + x];
        assert_eq!((at(400, 540), at(799, 719)), (255, 255), "white under");
        // The black game dot: the first four panel dots across and down (10 / 3, rounded up).
        assert_eq!((at(0, 0), at(3, 3)), (0, 0), "the black game dot");
        assert_eq!((at(4, 0), at(0, 4)), (255, 255));
        // A grey is the Game Boy's pattern for it, wherever the game dots fall.
        let mut grey = vec![170u8; 240 * 160];
        grey[1] = 85;
        let mut adv = vec![7u8; 825 * 1200];
        let mut gb = vec![7u8; 825 * 1200];
        paint(&mut adv, 825, &grey, PICTURE);
        paint(&mut gb, 825, &vec![170u8; W * H], PICTURE);
        let i = (PICTURE.y as usize + 300) * 825 + PICTURE.x as usize;
        assert_eq!(adv[i + 100..i + 140], gb[i + 100..i + 140]);
    }
}
