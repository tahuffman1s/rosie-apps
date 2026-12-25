//! Small things the console's own screens are drawn with: patterns, switches, rows of
//! choices, keys with what they do, stamps. Black and white only, as the screen is.

use crate::lcd::{self, Lcd, SH, SW};
use crate::pixel;
use rosie_app::rosie_ui::theme::{INK, PAPER};

pub fn dot(l: &mut Lcd, x: i32, y: i32, black: bool) {
    if x >= 0 && y >= 0 && x < SW && y < SH {
        l.c.pixels[(y * SW + x) as usize] = if black { INK } else { PAPER };
    }
}

/// How many patterns a label can have.
pub const LABELS: u8 = 6;

/// Whether the dot `xx, yy` of pattern `p` is black: 0 stripes, 1 dots, 2 checks, 3 lines,
/// 4 a grid, 5 crossed lines; 8 every other dot, 9 one dot in four.
pub fn pattern(p: u8, xx: i32, yy: i32) -> bool {
    match p {
        0 => (xx + yy) % 16 < 6,
        1 => {
            let (a, b) = (xx % 16 - 8, yy % 16 - 8);
            a * a + b * b < 14
        }
        2 => (xx / 14 + yy / 14) % 2 == 0,
        3 => yy % 12 < 4,
        4 => xx % 14 < 3 || yy % 14 < 3,
        5 => (xx - yy).rem_euclid(18) < 5 || (xx + yy) % 18 < 5,
        8 => (xx + yy) % 2 == 0,
        9 => xx % 2 == 0 && yy % 2 == 0,
        _ => false,
    }
}

/// A box filled with a pattern (see [`pattern`]), on what is there.
pub fn pat(l: &mut Lcd, x: i32, y: i32, w: i32, h: i32, p: u8) {
    for yy in 0..h {
        for xx in 0..w {
            if pattern(p, xx, yy) {
                dot(l, x + xx, y + yy, true);
            }
        }
    }
}

/// A line `t` dots wide around a box, black or white.
pub fn fr(l: &mut Lcd, x: i32, y: i32, w: i32, h: i32, t: i32, black: bool) {
    l.rect(x, y, w, t, black);
    l.rect(x, y + h - t, w, t, black);
    l.rect(x, y, t, h, black);
    l.rect(x + w - t, y, t, h, black);
}

/// A broken line around a box: something not there yet.
pub fn dashed(l: &mut Lcd, x: i32, y: i32, w: i32, h: i32) {
    let mut a = 0;
    while a < w {
        l.rect(x + a, y, 12.min(w - a), 4, true);
        l.rect(x + a, y + h - 4, 12.min(w - a), 4, true);
        a += 24;
    }
    let mut a = 0;
    while a < h {
        l.rect(x, y + a, 4, 12.min(h - a), true);
        l.rect(x + w - 4, y + a, 4, 12.min(h - a), true);
        a += 24;
    }
}

/// A round stamp with a word in it: black, or only its ring.
pub fn ring(l: &mut Lcd, cx: i32, cy: i32, r: i32, text: &str, size: i32, full: bool) {
    pixel::disc(&mut l.c, cx, cy, r, 2, INK);
    if !full {
        pixel::disc(&mut l.c, cx, cy, r - 4, 2, PAPER);
    }
    l.text_mid(text, cx - r, 2 * r, cy - 7 * size / 2, size, !full);
}

/// A ring of square dots: a place something is yet to come.
pub fn dotted_ring(l: &mut Lcd, cx: i32, cy: i32, r: i32) {
    for k in 0..24 {
        let t = k as f32 * std::f32::consts::TAU / 24.0;
        l.rect(
            cx + (t.cos() * r as f32) as i32 - 3,
            cy + (t.sin() * r as f32) as i32 - 3,
            6,
            6,
            true,
        );
    }
}

/// A triangle pointing up or down, `n` dots high, its top (or bottom) middle at `x, y`.
pub fn tri(l: &mut Lcd, x: i32, y: i32, n: i32, up: bool, black: bool) {
    for k in 0..n {
        let yy = if up { y + k } else { y + n - 1 - k };
        l.rect(x - k, yy, 2 * k + 2, 1, black);
    }
}

fn key_w(k: &str) -> i32 {
    lcd::width(k, 2) + 18
}

/// A key and what it does, from `x`; where the next one goes.
pub fn key(l: &mut Lcd, x: i32, y: i32, k: &str, label: &str) -> i32 {
    let w = key_w(k);
    l.rect(x + 2, y, w - 4, 26, true);
    l.rect(x, y + 2, w, 22, true);
    l.text(k, x + 10, y + 6, 2, false);
    l.text(label, x + w + 8, y + 6, 2, true);
    x + w + 8 + lcd::width(label, 2) + 26
}

/// How wide [`keys`] draws.
pub fn keys_width(keys: &[(&str, &str)]) -> i32 {
    keys.iter()
        .map(|(k, v)| key_w(k) + 8 + lcd::width(v, 2) + 26)
        .sum::<i32>()
        - 26
}

/// Keys and what they do, in the middle of `x .. x + w`.
pub fn keys(l: &mut Lcd, x: i32, w: i32, y: i32, keys: &[(&str, &str)]) {
    let mut at = x + (w - keys_width(keys)) / 2;
    for (k, v) in keys {
        at = key(l, at, y, k, v);
    }
}

/// Choices side by side, the chosen one filled, its right edge at `rx`, `h` dots high;
/// `inv` on a black row. Returns where each choice is, to be touched.
pub fn seg(
    l: &mut Lcd,
    rx: i32,
    y: i32,
    h: i32,
    items: &[&str],
    on: usize,
    inv: bool,
) -> Vec<(i32, i32, i32, i32)> {
    let ws: Vec<i32> = items.iter().map(|t| lcd::width(t, 2) + 20).collect();
    let mut x = rx - ws.iter().sum::<i32>();
    fr(l, x - 3, y - 3, ws.iter().sum::<i32>() + 6, h + 6, 3, !inv);
    let mut out = Vec::new();
    for (i, t) in items.iter().enumerate() {
        if i == on {
            l.rect(x, y, ws[i], h, !inv);
        }
        l.text(t, x + 10, y + (h - 14) / 2, 2, (i == on) == inv);
        out.push((x, y - 3, ws[i], h + 6));
        x += ws[i];
    }
    out
}

/// A switch as a handheld has on its edge: its knob to the right when on.
pub fn switch(l: &mut Lcd, rx: i32, y: i32, h: i32, on: bool, inv: bool) {
    let x = rx - 72;
    fr(l, x, y, 72, h, 3, !inv);
    if on {
        l.rect(x + 6, y + 6, 60, h - 12, !inv);
        l.rect(x + 42, y + 3, 27, h - 6, inv);
        fr(l, x + 42, y + 3, 27, h - 6, 3, !inv);
    } else {
        l.rect(x + 6, y + 6, 24, h - 12, !inv);
    }
}

/// A little console, each of its dots `s` screen dots: the pad on one side, A and B on
/// the other; the buttons in `lit` (as `machine::button` has them) drawn pressed.
pub fn mini(l: &mut Lcd, x: i32, y: i32, s: i32, lefty: bool, lit: u16) {
    use crate::machine::button;
    l.rect(x, y, 30 * s, 40 * s, false);
    fr(l, x, y, 30 * s, 40 * s, s, true);
    fr(l, x + 4 * s, y + 4 * s, 22 * s, 16 * s, s, true);
    pat(l, x + 6 * s, y + 6 * s, 18 * s, 12 * s, 9);
    let (px, bx) = if lefty { (18, 3) } else { (4, 17) };
    let (cx, cy) = (x + (px + 3) * s, y + 28 * s);
    l.rect(cx, cy - 3 * s, 3 * s, 9 * s, true);
    l.rect(cx - 3 * s, cy, 9 * s, 3 * s, true);
    for (bit, dx, dy) in [
        (button::UP, 0, -3),
        (button::DOWN, 0, 3),
        (button::LEFT, -3, 0),
        (button::RIGHT, 3, 0),
    ] {
        if lit & bit != 0 {
            l.rect(
                cx + dx * s + s / 2,
                cy + dy * s + s / 2,
                2 * s,
                2 * s,
                false,
            );
        }
    }
    for (bit, ax, ay) in [(button::A, bx + 8, 28), (button::B, bx + 3, 32)] {
        pixel::disc(&mut l.c, x + ax * s, y + ay * s, 2 * s, 1, INK);
        if lit & bit != 0 {
            pixel::disc(&mut l.c, x + ax * s, y + ay * s, s, 1, PAPER);
        }
    }
}
