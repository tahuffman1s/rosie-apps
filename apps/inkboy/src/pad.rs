//! The game screen: where the picture and the buttons are, which button a finger is on,
//! and the picture scaled up for the panel.
//!
//! The picture is five panel dots to one game dot. Greys the chosen panel mode cannot show
//! are made of a fixed pattern of the two nearest it can, so a part of the picture that
//! does not change in the game does not change on the panel either.

use rosie_app::rosie_ui::canvas::{Canvas, GreyImage};
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::Rect;

use crate::art::Art;
use crate::core::{H, W};
use crate::machine::button;
use crate::pixel;

/// Panel dots per game dot for the Game Boy's picture.
pub const SCALE: i32 = 5;
/// The console's front around the picture, on the 825 by 1200 screen: from the top edge
/// and side to side, with the game's label in the band above the picture.
pub const BEZEL: Rect = Rect::new(0, 0, 825, 884);
/// Where the picture is: room for the Game Boy's at five panel dots a game dot. A picture of
/// another size is placed in it by its [`View`].
pub const PICTURE: Rect = Rect::new(12, 104, (W as i32 * SCALE) as u32, (H as i32 * SCALE) as u32);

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

impl View {
    /// A picture `w` by `h`, as large as fits.
    pub fn of(w: usize, h: usize) -> View {
        let (aw, ah) = (PICTURE.w as usize, PICTURE.h as usize);
        let (num, den) = if aw * h <= ah * w { (aw, w) } else { (ah, h) };
        let g = gcd(num, den);
        let (num, den) = (num / g, den / g);
        let (pw, ph) = ((w * num).div_ceil(den), (h * num).div_ceil(den));
        // At the top, as a console's screen is, the room left over under it.
        View { w, h, num, den, x0: (aw - pw) / 2, y0: 0, pw, ph }
    }

    /// The picture whose greys are `len` long: the Game Boy's unless another size has as
    /// many.
    pub fn for_len(len: usize) -> View {
        let (w, h) = SIZES.into_iter().find(|(w, h)| w * h == len).unwrap_or((W, H));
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

    /// Whether this is the Game Boy's: five panel dots a game dot, filling [`PICTURE`].
    fn whole(&self) -> bool {
        self.num == SCALE as usize && self.den == 1 && self.x0 == 0 && self.y0 == 0
    }
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The strip of the glass under the picture that holds the console's name.
const NAME_H: i32 = 52;
/// The label's height, and the most it may be wide.
const LABEL_H: i32 = 82;
const LABEL_MAX_W: i32 = 600;

const DPAD: (i32, i32) = (190, 1023);
/// How far from its middle the direction pad still answers, and the still spot in the middle.
const DPAD_REACH: i32 = 180;
const DPAD_REST: i32 = 24;
const ARM: i32 = 132;
const ARM_W: i32 = 88;
const A: (i32, i32) = (712, 968);
const B: (i32, i32) = (566, 1068);
const ROUND: i32 = 72;
const ROUND_REACH: i32 = 112;
/// How far a button stands off its shadow, and how far it goes down when pressed.
const LIFT: i32 = 8;
const PUSH: i32 = 6;
const MENU: Rect = Rect::new(305, 888, 104, 54);
const FAST: Rect = Rect::new(421, 888, 104, 54);
const SELECT: Rect = Rect::new(305, 1144, 104, 50);
const START: Rect = Rect::new(421, 1144, 104, 50);

/// Which console the front is: its name under the screen, and its buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    GameBoy,
    Color,
    /// With L and R, the glass close around the game's picture.
    Advance,
    /// The Advance's front while the console's own screen (a menu) is on it: the glass
    /// as large as the Game Boy's, for the screen fills it.
    AdvanceWide,
}

impl Look {
    /// An Advance, either way.
    pub fn advance(self) -> bool {
        matches!(self, Look::Advance | Look::AdvanceWide)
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
    if look == Look::Advance { 72 } else { 0 }
}

fn raised(r: Rect, look: Look) -> Rect {
    Rect::new(r.x, r.y - rise(look), r.w, r.h)
}

/// Draw with `f` some of the buttons, in `area` where they are on the Game Boy, into `c`
/// where they are on `look`; returns where that is. With `over`, only what `f` drew
/// (not the body's grey) is put on what is there.
fn at_controls(c: &mut Canvas, look: Look, area: Rect, over: bool, f: impl FnOnce(&mut Canvas)) -> Rect {
    let up = rise(look);
    if up == 0 {
        f(c);
        return area;
    }
    let mut s = Canvas::new(c.width, c.height);
    s.fill(BODY_GREY);
    f(&mut s);
    let w = c.width as usize;
    let (x0, x1) = (area.x as usize, area.right() as usize);
    for y in area.y..area.bottom() {
        let from = y as usize * w;
        let to = (y - up) as usize * w;
        if over {
            for x in x0..x1 {
                let p = s.pixels[from + x];
                if p != BODY_GREY {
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
        let v = View::of(240, 160);
        Rect::new(PICTURE.x + v.x0 as i32, PICTURE.y + v.y0 as i32, v.pw as u32, v.ph as u32)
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
fn bezel(look: Look) -> Rect {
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
    Fast,
    /// On the console's screen, this far from its top left corner (panel dots).
    Screen(i32, i32),
}

fn grown(r: Rect, by: i32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2 * by as u32, r.h + 2 * by as u32)
}

fn dist2(p: (i32, i32), x: i32, y: i32) -> i32 {
    (x - p.0).pow(2) + (y - p.1).pow(2)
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
    // Under an Advance's front, its controller, the buttons higher up than on the Game Boy.
    let below = look == Look::Advance && y >= bezel(look).bottom();
    let y = if below { y + rise(look) } else { y };
    if !below && PICTURE.contains(x, y) {
        return Hit::Screen(x - PICTURE.x, y - PICTURE.y);
    }
    // The console's front around the picture opens the menu, as does MENU.
    if (!below && bezel(look).contains(x, y)) || grown(MENU, 6).contains(x, y) {
        return Hit::Menu;
    }
    if grown(FAST, 6).contains(x, y) {
        return Hit::Fast;
    }
    if grown(SELECT, 10).contains(x, y) {
        return Hit::Buttons(button::SELECT);
    }
    if grown(START, 10).contains(x, y) {
        return Hit::Buttons(button::START);
    }
    let (da, db) = (dist2(A, x, y), dist2(B, x, y));
    if da.min(db) <= ROUND_REACH * ROUND_REACH {
        return Hit::Buttons(if da <= db { button::A } else { button::B });
    }
    let d = dist2(DPAD, x, y);
    if (DPAD_REST * DPAD_REST..=DPAD_REACH * DPAD_REACH).contains(&d) {
        let (dx, dy) = (x - DPAD.0, y - DPAD.1);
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
fn key_shaped(c: &mut Canvas, r: Rect, s: &str, down: bool, corners: [bool; 4], size: i32) {
    let (face_grey, mark) = face_and_mark();
    let face = |dx: i32| Rect::new(r.x + dx, r.y + dx, r.w - KEY_LIFT as u32, r.h - KEY_LIFT as u32);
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
                            c.pixels[(py * c.width as i32 + px) as usize] = if dark { INK } else { PAPER };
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
    let face = Rect::new(r.x, r.bottom() - edge - (r.h as i32 - SHOULDER_EDGE), r.w, r.h - SHOULDER_EDGE as u32);
    plate(c, face, radii.map(|v| v.min(face.h as i32 / 2)), 4, PAPER);
    // A line across the face, as the ridge of the real one.
    let y = face.y + face.h as i32 - 10;
    c.fill_rect(Rect::new(face.x + 16, y, face.w - 32, 2), INK);
    pixel::mid_of(c, s, Rect::new(face.x, face.y, face.w, face.h - 10), 3, INK, true);
}

/// MENU, pressed or not; returns its place.
pub fn draw_menu(c: &mut Canvas, down: bool, look: Look) -> Rect {
    at_controls(c, look, MENU, false, |c| key(c, MENU, "MENU", down))
}

/// Whether a finger at this place is on the MENU key itself (not on the picture).
pub fn on_menu_key(x: i32, y: i32, look: Look) -> bool {
    grown(raised(MENU, look), 6).contains(x, y)
}

/// The "Fast" button alone (it changes while playing); returns its place. While fast
/// forward is on it stays down, with the speed on it.
pub fn draw_fast(c: &mut Canvas, on: bool, speed: u32, look: Look) -> Rect {
    at_controls(c, look, FAST, false, |c| {
        if on {
            key(c, FAST, &format!("\u{d7}{speed} ON"), true);
        } else {
            key(c, FAST, "FAST", false);
        }
    })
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
        c.fill_rect(Rect::new(r.x + left, y, (r.w as i32 - left - right).max(0) as u32, h as u32), grey);
        y += step;
    }
}

/// The console's front around the picture, the same for every game: the first console's
/// grey, square but for its round bottom right corner, with two lines across the top. The
/// label in the band above the picture shows the game's art, or its name.
fn draw_bezel(c: &mut Canvas, name: &str, look: Look, art: Option<&Art>) {
    // Square at the top, where it meets the edge of the screen.
    plate(c, bezel(look), [0, 0, 40, 8], 4, BODY_GREY);
    let label = draw_label(c, name, look, art, false);
    // Two lines across the top, broken by the label, level with its middle.
    for (dy, grey) in [(-10, INK), (2, LINE)] {
        let y = label.y + LABEL_H / 2 + dy;
        let (left, right) = (BEZEL.x + 20, BEZEL.right() - 20);
        if label.x - 16 > left {
            c.fill_rect(Rect::new(left, y, (label.x - 16 - left) as u32, 4), grey);
        }
        let from = label.right() + 16;
        if right > from {
            c.fill_rect(Rect::new(from, y, (right - from) as u32, 4), grey);
        }
    }
    // The power light, at the left of the band, in a white ring, and its word in white
    // beside it.
    let (lx, ly) = led_at(look);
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

/// The label above the picture: where it is. With `measure` it is only measured.
fn draw_label(c: &mut Canvas, name: &str, look: Look, art: Option<&Art>, measure: bool) -> Rect {
    let inner_h = LABEL_H - 18;
    let fit = |w: u32, h: u32, max_w: i32| -> (i32, i32) {
        let scale = (inner_h as f32 / h as f32).min(max_w as f32 / w as f32);
        (((w as f32 * scale).round() as i32).max(1), ((h as f32 * scale).round() as i32).max(1))
    };
    // What goes in, and how wide it is.
    let text_scale = |s: &str, room: i32| {
        if pixel::width_of(s, 3, true) <= room {
            3
        } else {
            2
        }
    };
    let (content_w, kind) = match art {
        Some(Art::Logo(img)) => {
            let (w, _) = fit(img.width, img.height, LABEL_MAX_W - 32);
            (w, 0)
        }
        Some(Art::Cover(img)) => {
            let (w, _) = fit(img.width, img.height, 120);
            let room = LABEL_MAX_W - 24 - w - 12;
            let shown = shown_name(name, room);
            (w + 12 + pixel::width_of(&shown, text_scale(&shown, room), true), 1)
        }
        None => {
            let room = LABEL_MAX_W - 40;
            let shown = shown_name(name, room);
            (pixel::width_of(&shown, text_scale(&shown, room), true) + 16, 2)
        }
    };
    // Between the shoulder buttons, on an Advance.
    let max_w = LABEL_MAX_W;
    let w = (content_w + 32).clamp(160, max_w);
    let b = band(look);
    let r = Rect::new(b.x + (b.w as i32 - w) / 2, b.y + (b.h as i32 - LABEL_H) / 2, w as u32, LABEL_H as u32);
    if measure {
        return r;
    }
    // A label stuck on the front: a black edge with round corners standing off the body on
    // its shadow, white, and a fine grey line just inside the edge.
    let inset = |d: i32| Rect::new(r.x + d, r.y + d, (w - 2 * d) as u32, (LABEL_H - 2 * d) as u32);
    plate(c, Rect::new(r.x + 6, r.y + 6, r.w, r.h), [16; 4], 4, INK);
    plate(c, r, [16; 4], 4, INK);
    plate(c, inset(4), [12; 4], 4, PAPER);
    plate(c, inset(6), [8; 4], 2, LINE);
    plate(c, inset(8), [8; 4], 2, PAPER);
    let inner = Rect::new(r.x + 16, r.y + 9, (w - 32) as u32, inner_h as u32);
    // The art with its greys spread from black to white, so a pale logo prints strong.
    let art = art.map(|a| match a {
        Art::Logo(img) => Art::Logo(strong(img)),
        Art::Cover(img) => Art::Cover(strong(img)),
    });
    let art = art.as_ref();
    match (art, kind) {
        (Some(Art::Logo(img)), _) => {
            let (iw, ih) = fit(img.width, img.height, LABEL_MAX_W - 32);
            let dst = Rect::new(
                inner.x + (inner.w as i32 - iw) / 2,
                inner.y + (inner.h as i32 - ih) / 2,
                iw as u32,
                ih as u32,
            );
            c.draw_image(img, dst);
        }
        (Some(Art::Cover(img)), _) => {
            let (iw, ih) = fit(img.width, img.height, 120);
            c.draw_image(img, Rect::new(inner.x, inner.y + (inner.h as i32 - ih) / 2, iw as u32, ih as u32));
            let room = inner.w as i32 - iw - 12;
            let shown = shown_name(name, room);
            let text = Rect::new(inner.x + iw + 12, inner.y, room as u32, inner.h);
            pixel::mid_of(c, &shown, text, text_scale(&shown, room), INK, true);
        }
        _ => {
            let shown = shown_name(name, inner.w as i32);
            pixel::mid_of(c, &shown, inner, text_scale(&shown, inner.w as i32), INK, true);
        }
    }
    r
}

/// `img` with its greys spread from black to nearly white and darkened a little, the white
/// around it left alone: art made for colour (a yellow logo) still reads in greys.
pub fn strong(img: &GreyImage) -> GreyImage {
    let inked = || img.pixels.iter().copied().filter(|p| *p < 248);
    let (lo, hi) = (inked().min().unwrap_or(0), inked().max().unwrap_or(255));
    let pixels = img
        .pixels
        .iter()
        .map(|&p| {
            if p >= 248 || hi <= lo {
                p
            } else {
                let v = (p - lo) as f32 / (hi - lo) as f32;
                (v.powf(1.3) * 225.0) as u8
            }
        })
        .collect();
    GreyImage { width: img.width, height: img.height, pixels }
}

/// The game's name, shortened to fit `room` dots at the smaller size.
fn shown_name(name: &str, room: i32) -> String {
    let cols = (room / pixel::width_of("M", 2, true)).max(4) as usize;
    pixel::wrap(name, cols, 1).into_iter().next().unwrap_or_default()
}

/// Everything on the game screen but the picture: the front of a console.
pub fn draw_frame(c: &mut Canvas, name: &str, look: Look, art: Option<&Art>, fast: bool, speed: u32) {
    // The console's body, from edge to edge, the buttons on it.
    c.fill(BODY_GREY);
    draw_bezel(c, name, look, art);
    draw_controls(c, 0, fast, speed, look);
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
    pixel::checker(c, Rect::new(0, top + 16, w as u32, 10), 2, LINE, BODY_GREY);
    pixel::checker(c, Rect::new(0, top + 26, w as u32, 14), 2, INK_3, BODY_GREY);
    // The sides: lit on the left, in shade on the right, and the shaded underside.
    c.fill_rect(Rect::new(0, top + 10, 4, (h - top - 10) as u32), LINE);
    pixel::checker(c, Rect::new(4, top + 16, 6, (h - top - 16) as u32), 2, LINE, BODY_GREY);
    c.fill_rect(Rect::new(w - 6, top + 10, 6, (h - top - 10) as u32), INK);
    pixel::checker(c, Rect::new(w - 14, top + 10, 8, (h - top - 10) as u32), 2, INK, BODY_GREY);
    c.fill_rect(Rect::new(0, h - 6, w as u32, 6), INK);
    pixel::checker(c, Rect::new(6, h - 14, (w - 20) as u32, 8), 2, INK, BODY_GREY);
}

/// The grey of the console's body, the first console's, for every game.
const BODY_GREY: u8 = INK_2;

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
        Look::Advance | Look::AdvanceWide => gap + pixel::width_of("ADVANCE", size, true),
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

/// The label alone, after the art arrived; returns its place (the band above the picture).
pub fn draw_art(c: &mut Canvas, name: &str, look: Look, art: Option<&Art>) -> Rect {
    // The band is drawn again whole, on a canvas of its own: the label may have grown.
    let mut fresh = Canvas::new(c.width, c.height);
    fresh.fill(BODY_GREY);
    draw_bezel(&mut fresh, name, look, art);
    let b = band(look);
    for y in b.y..b.bottom() {
        let o = y as usize * c.width as usize;
        let row = o + b.x as usize..o + b.right() as usize;
        c.pixels[row.clone()].copy_from_slice(&fresh.pixels[row]);
    }
    b
}

/// The buttons, those in `down` pressed: sunk onto their shadows.
pub fn draw_controls(c: &mut Canvas, down: u16, fast: bool, speed: u32, look: Look) {
    if look == Look::Advance {
        // The raised controller afresh, the buttons on it.
        draw_controller(c, bezel(look).bottom());
    }
    at_controls(c, look, CONTROLS, true, |c| draw_buttons(c, down, fast, speed));
    if look == Look::Advance {
        draw_shoulders(c, down);
    }
}

/// The buttons the Game Boy has, where it has them.
fn draw_buttons(c: &mut Canvas, down: u16, fast: bool, speed: u32) {
    let (face, mark) = face_and_mark();
    key(c, MENU, "MENU", false);
    if fast {
        key(c, FAST, &format!("\u{d7}{speed} ON"), true);
    } else {
        key(c, FAST, "FAST", false);
    }
    key(c, SELECT, "SELECT", down & button::SELECT != 0);
    key(c, START, "START", down & button::START != 0);

    // The direction pad: a cross of square dots with a pointer on each arm, standing on
    // its shadow. Held, it tips towards the shadow, and the arms held turn grey.
    let dirs = down & 0x0F;
    let (x, y) = DPAD;
    let across = |dx: i32, dy: i32| Rect::new(x - ARM + dx, y - ARM_W / 2 + dy, 2 * ARM as u32, ARM_W as u32);
    let along = |dx: i32, dy: i32| Rect::new(x - ARM_W / 2 + dx, y - ARM + dy, ARM_W as u32, 2 * ARM as u32);
    // The shadow, its stepped corners as the cross's own: under where the pad stands, and
    // where it tips to, so that tipping uncovers only shadow.
    for r in [across(0, 0), along(0, 0), across(LIFT, LIFT), along(LIFT, LIFT)] {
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
                Rect::new(x0, y - ARM_W / 2 + 8, (half - 8) as u32, (ARM_W - 16) as u32)
            } else {
                let y0 = if dy > 0 { y + ARM_W / 2 } else { y - ARM + 8 };
                Rect::new(x - ARM_W / 2 + 8, y0, (ARM_W - 16) as u32, (half - 8) as u32)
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

    for (at, name, bit) in [(A, "A", button::A), (B, "B", button::B)] {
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
}

/// [`pixel::disc`] in the shadow's pattern.
fn disc_shade(c: &mut Canvas, cx: i32, cy: i32, radius: i32, cell: i32) {
    let n = radius / cell;
    for row in -n..n {
        let my = row * cell + cell / 2;
        let half = (((radius * radius - my * my).max(0) as f32).sqrt() / cell as f32).round() as i32;
        if half > 0 {
            shade(c, Rect::new(cx - half * cell, cy + row * cell, (2 * half * cell) as u32, cell as u32));
        }
    }
}

/// The parts of the screen that change when the buttons held go from `was` to `now`.
pub fn pressed_areas(was: u16, now: u16, look: Look) -> Vec<Rect> {
    let changed = was ^ now;
    let mut out = Vec::new();
    if changed & 0x0F != 0 {
        let reach = ARM + LIFT;
        out.push(Rect::new(DPAD.0 - ARM, DPAD.1 - ARM, (ARM + reach) as u32, (ARM + reach) as u32));
    }
    for (bit, at) in [(button::A, A), (button::B, B)] {
        if changed & bit != 0 {
            let side = (2 * ROUND + LIFT.max(PUSH)) as u32;
            out.push(Rect::new(at.0 - ROUND, at.1 - ROUND, side, side));
        }
    }
    for (bit, r) in [(button::SELECT, SELECT), (button::START, START)] {
        if changed & bit != 0 {
            out.push(r);
        }
    }
    let mut out: Vec<Rect> = out.into_iter().map(|r| raised(r, look)).collect();
    if look == Look::Advance {
        for (bit, r) in [(button::L, L_KEY), (button::R, R_KEY)] {
            if changed & bit != 0 {
                out.push(r);
            }
        }
    }
    out
}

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

/// How many of a game dot's 25 panel dots are black for a grey (white 255).
#[inline]
pub fn blacks(grey: u8) -> usize {
    ((255 - grey as usize) * 25 + 127) / 255
}

/// Paint the part `rect` of [`PICTURE`] (screen dots) from the picture `grey` (white 255)
/// into the screen `pixels` (`width` across), in black and white. Each game dot is a fixed
/// pattern of panel dots for its grey: a game dot looks the same wherever it is, and its
/// edges stay sharp.
pub fn paint(pixels: &mut [u8], width: usize, grey: &[u8], rect: Rect) {
    let r = rect.intersect(&PICTURE);
    let at = ((r.x - PICTURE.x) as usize, (r.y - PICTURE.y) as usize, r.w as usize, r.h as usize);
    paint_at(pixels, width, (PICTURE.x as usize, PICTURE.y as usize), grey, at);
}

/// [`paint`] into pixels whose picture starts at `origin`: panel dots `(x, y, w, h)` of
/// the picture's area.
pub fn paint_at(
    pixels: &mut [u8],
    width: usize,
    origin: (usize, usize),
    grey: &[u8],
    area: (usize, usize, usize, usize),
) {
    let v = View::for_len(grey.len());
    let (ax, ay, aw, ah) = area;
    if v.whole() && ax % 5 == 0 && aw % 5 == 0 {
        // The Game Boy's: five dots at a time.
        for py in ay..ay + ah {
            let (y, sub) = (py / 5, py % 5);
            let dots = &grey[y * v.w + ax / 5..y * v.w + (ax + aw) / 5];
            let o = (origin.1 + py) * width + origin.0 + ax;
            for (out, g) in pixels[o..o + aw].chunks_exact_mut(5).zip(dots) {
                out.copy_from_slice(&PATTERNS[blacks(*g)][sub]);
            }
        }
        return;
    }
    // Any other: each panel dot black where the Game Boy's pattern for its game dot's grey
    // is, the patterns laid on the panel as the Game Boy's are, so the greys look the same.
    for py in ay..ay + ah {
        let o = (origin.1 + py) * width + origin.0;
        let row = &mut pixels[o + ax..o + ax + aw];
        if py < v.y0 || py >= v.y0 + v.ph {
            row.fill(255);
            continue;
        }
        let y = v.dot(py - v.y0);
        let dots = &grey[y * v.w..(y + 1) * v.w];
        let dither = &DITHER[py % 5];
        for (i, out) in row.iter_mut().enumerate() {
            let px = ax + i;
            *out = if px < v.x0 || px >= v.x0 + v.pw {
                255
            } else if (dither[px % 5] as usize) < blacks(dots[v.dot(px - v.x0)]) {
                0
            } else {
                255
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingers_find_their_buttons() {
        assert_eq!(hit(400, 400, Look::GameBoy), Hit::Screen(388, 296));
        assert_eq!(hit(400, 70, Look::GameBoy), Hit::Menu, "the label");
        assert_eq!(hit(350, 895, Look::GameBoy), Hit::Menu);
        assert_eq!(hit(470, 895, Look::GameBoy), Hit::Fast);
        assert_eq!(hit(712, 948, Look::GameBoy), Hit::Buttons(button::A));
        assert_eq!(hit(566, 1048, Look::GameBoy), Hit::Buttons(button::B));
        assert_eq!(hit(470, 1148, Look::GameBoy), Hit::Buttons(button::START));
        assert_eq!(hit(350, 1148, Look::GameBoy), Hit::Buttons(button::SELECT));
        assert_eq!(hit(290, 995, Look::GameBoy), Hit::Buttons(button::RIGHT));
        assert_eq!(hit(90, 1008, Look::GameBoy), Hit::Buttons(button::LEFT));
        assert_eq!(hit(195, 900, Look::GameBoy), Hit::Buttons(button::UP));
        assert_eq!(hit(190, 1100, Look::GameBoy), Hit::Buttons(button::DOWN));
        assert_eq!(hit(270, 923, Look::GameBoy), Hit::Buttons(button::UP | button::RIGHT));
        assert_eq!(hit(190, 1003, Look::GameBoy), Hit::Buttons(0));
        assert_eq!(hit(650, 1190, Look::GameBoy), Hit::Buttons(0));
        // On the Advance, L and R are tabs under the glass; while a menu shows, the glass
        // is there instead.
        assert_eq!(hit(40, 720, Look::Advance), Hit::Buttons(button::L));
        assert_eq!(hit(780, 720, Look::Advance), Hit::Buttons(button::R));
        assert_eq!(hit(400, 70, Look::Advance), Hit::Menu);
        assert_eq!(hit(712, 896, Look::Advance), Hit::Buttons(button::A));
        assert_eq!(hit(40, 740, Look::AdvanceWide), Hit::Screen(28, 636));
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
        assert_eq!(v, View { w: 240, h: 160, num: 10, den: 3, x0: 0, y0: 0, pw: 800, ph: 534 });
        assert_eq!(View::for_len(240 * 160), v);
        assert_eq!(View::for_len(W * H), View::of(W, H));
        assert_eq!(View::of(W, H), View { w: W, h: H, num: 5, den: 1, x0: 0, y0: 0, pw: 800, ph: 720 });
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
