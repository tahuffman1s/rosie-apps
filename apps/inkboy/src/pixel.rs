//! The look of the app: everything is drawn in big square dots, as on the consoles it
//! plays. Letters of our own (`font.rs`), frames with stepped corners, hard shadows,
//! checkered greys and a few small pictures.
//!
//! Nothing here moves: an e-ink panel is slow, and what stands still stays sharp.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::{INK, PAPER};
use rosie_app::rosie_ui::Rect;

use crate::font::GLYPHS;

/// Dots from one letter to the next, and from one line to the next.
pub const ADVANCE: i32 = 6;
pub const LEADING: i32 = 10;
/// Dots a letter is high above the line (capitals and digits).
pub const CAP: i32 = 7;

/// A letter's rows. What the font does not have is shown as its nearest plain letter, or
/// as a question mark.
pub fn glyph(ch: char) -> &'static [u8; 8] {
    let i = match ch {
        ' '..='~' => ch as usize - 32,
        '\u{d7}' => 95,
        '\u{b7}' | '\u{2022}' => 96,
        '\u{25b6}' => 97,
        '\u{25c0}' => 98,
        '\u{2665}' => 99,
        '\u{2605}' => 100,
        '\u{2018}' | '\u{2019}' => '\'' as usize - 32,
        '\u{201c}' | '\u{201d}' => '"' as usize - 32,
        '\u{2013}' | '\u{2014}' => '-' as usize - 32,
        '\u{a0}' => 0,
        _ => plain(ch) as usize - 32,
    };
    &GLYPHS[i]
}

/// An accented letter without its accent.
fn plain(ch: char) -> char {
    const FROM: &str = "ÀÁÂÃÄÅàáâãäåÇçÈÉÊËèéêëÌÍÎÏìíîïÑñÒÓÔÕÖØòóôõöøÙÚÛÜùúûüÝýÿß";
    const TO: &str = "AAAAAAaaaaaaCcEEEEeeeeIIIIiiiiNnOOOOOOooooooUUUUuuuuYyys";
    FROM.chars()
        .position(|c| c == ch)
        .and_then(|i| TO.chars().nth(i))
        .unwrap_or('?')
}

/// Letters whose gaps would close if every dot were doubled have a thick shape of their
/// own, six dots wide.
fn thick(ch: char) -> Option<&'static [u8; 8]> {
    Some(match ch {
        'M' => &[0x21, 0x33, 0x3F, 0x2D, 0x2D, 0x21, 0x21, 0],
        'W' => &[0x21, 0x21, 0x2D, 0x2D, 0x3F, 0x33, 0x21, 0],
        'N' => &[0x33, 0x3B, 0x3F, 0x37, 0x33, 0x33, 0x33, 0],
        'm' => &[0, 0, 0x3E, 0x35, 0x35, 0x35, 0x35, 0],
        'w' => &[0, 0, 0x35, 0x35, 0x35, 0x35, 0x1A, 0],
        _ => return None,
    })
}

/// Dots from one letter to the next: thick letters are a dot wider.
pub fn advance(bold: bool) -> i32 {
    ADVANCE + bold as i32
}

/// How wide a line of text is, in screen dots.
pub fn width(s: &str, scale: i32) -> i32 {
    width_of(s, scale, false)
}

pub fn width_of(s: &str, scale: i32, bold: bool) -> i32 {
    let n = s.chars().count() as i32;
    (n * advance(bold) - (n > 0) as i32) * scale
}

/// One line of text with its top left corner at (x, y).
pub fn text(c: &mut Canvas, s: &str, x: i32, y: i32, scale: i32, grey: u8) {
    text_of(c, s, x, y, scale, grey, false);
}

/// One line of text; thick letters have every dot doubled sideways.
pub fn text_of(c: &mut Canvas, s: &str, x: i32, y: i32, scale: i32, grey: u8, bold: bool) {
    let mut gx = x;
    for ch in s.chars() {
        let wide = thick(ch);
        for (row, bits) in glyph(ch).iter().enumerate() {
            let bits = if let Some(wide) = wide.filter(|_| bold) {
                wide[row] as u16
            } else if bold {
                (*bits as u16) << 1 | *bits as u16
            } else {
                (*bits as u16) << 1
            };
            // Runs of dots as one rectangle each.
            let mut col = 0;
            while col < 6 {
                if bits & (0x20 >> col) == 0 {
                    col += 1;
                    continue;
                }
                let start = col;
                while col < 6 && bits & (0x20 >> col) != 0 {
                    col += 1;
                }
                c.fill_rect(
                    Rect::new(
                        gx + start * scale,
                        y + row as i32 * scale,
                        ((col - start) * scale) as u32,
                        scale as u32,
                    ),
                    grey,
                );
            }
        }
        gx += advance(bold) * scale;
    }
}

/// A line of text in the middle of `r` (capitals centred; tails hang below).
pub fn text_mid(c: &mut Canvas, s: &str, r: Rect, scale: i32, grey: u8) {
    mid_of(c, s, r, scale, grey, false);
}

pub fn mid_of(c: &mut Canvas, s: &str, r: Rect, scale: i32, grey: u8, bold: bool) {
    let x = r.x + (r.w as i32 - width_of(s, scale, bold)) / 2;
    let y = r.y + (r.h as i32 - CAP * scale) / 2;
    text_of(c, s, x, y, scale, grey, bold);
}

/// Text broken into lines of at most `cols` letters, at spaces where it can. With `most`
/// lines allowed, what does not fit ends in three dots.
pub fn wrap(s: &str, cols: usize, most: usize) -> Vec<String> {
    let cols = cols.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut len = 0usize;
    for word in s.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        loop {
            let need = word.len() + (len > 0) as usize;
            if len + need <= cols {
                if len > 0 {
                    line.push(' ');
                }
                line.extend(word.iter());
                len += need;
                break;
            }
            if len > 0 {
                lines.push(std::mem::take(&mut line));
                len = 0;
                continue;
            }
            // A word longer than a line is cut.
            lines.push(word.drain(..cols).collect());
        }
    }
    if len > 0 {
        lines.push(line);
    }
    if lines.len() > most.max(1) {
        lines.truncate(most.max(1));
        let last = lines.last_mut().unwrap();
        let keep: String = last.chars().take(cols.saturating_sub(3)).collect();
        *last = format!("{}...", keep.trim_end());
    }
    lines
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(x, y, w.max(0) as u32, h.max(0) as u32)
}

/// A filled box whose corners are cut by one step of `t` dots.
pub fn block(c: &mut Canvas, r: Rect, t: i32, grey: u8) {
    let (w, h) = (r.w as i32, r.h as i32);
    c.fill_rect(rect(r.x + t, r.y, w - 2 * t, h), grey);
    c.fill_rect(rect(r.x, r.y + t, w, h - 2 * t), grey);
}

/// A box with a border `t` dots thick and stepped corners, filled inside.
pub fn frame(c: &mut Canvas, r: Rect, t: i32, border: u8, fill: u8) {
    block(c, r, t, border);
    block(
        c,
        rect(r.x + t, r.y + t, r.w as i32 - 2 * t, r.h as i32 - 2 * t),
        t,
        fill,
    );
}

/// A box that stands off the page: a frame with a hard shadow to the right and below.
/// The box itself is `r` less the shadow.
pub fn raised(c: &mut Canvas, r: Rect, t: i32, fill: u8) -> Rect {
    let top = rect(r.x, r.y, r.w as i32 - t, r.h as i32 - t);
    block(
        c,
        rect(r.x + t, r.y + t, top.w as i32, top.h as i32),
        t,
        INK,
    );
    frame(c, top, t, INK, fill);
    top
}

/// The box of a talking screen: a thick frame, a gap and a thin one.
pub fn dialog(c: &mut Canvas, r: Rect, t: i32) {
    frame(c, r, t, INK, PAPER);
    let g = 2 * t;
    let inner = rect(r.x + g, r.y + g, r.w as i32 - 2 * g, r.h as i32 - 2 * g);
    frame(c, inner, t / 2, INK, PAPER);
}

/// A checkerboard of `cell`-dot squares in two greys: the grey of a screen with few.
pub fn checker(c: &mut Canvas, r: Rect, cell: i32, a: u8, b: u8) {
    c.fill_rect(r, a);
    let (x1, y1) = (r.x + r.w as i32, r.y + r.h as i32);
    let mut y = r.y;
    let mut odd_row = false;
    while y < y1 {
        let mut x = r.x + if odd_row { cell } else { 0 };
        while x < x1 {
            c.fill_rect(rect(x, y, cell.min(x1 - x), cell.min(y1 - y)), b);
            x += 2 * cell;
        }
        y += cell;
        odd_row = !odd_row;
    }
}

/// A row of square dots: the line between two things.
pub fn dotted(c: &mut Canvas, x: i32, y: i32, w: i32, dot: i32, grey: u8) {
    let mut at = x;
    while at + dot <= x + w {
        c.fill_rect(rect(at, y, dot, dot), grey);
        at += 3 * dot;
    }
}

/// A disc made of `cell`-dot squares.
pub fn disc(c: &mut Canvas, cx: i32, cy: i32, radius: i32, cell: i32, grey: u8) {
    let n = radius / cell;
    for row in -n..n {
        // The widest run of squares whose middles are inside the circle.
        let my = row * cell + cell / 2;
        let half =
            (((radius * radius - my * my).max(0) as f32).sqrt() / cell as f32).round() as i32;
        if half > 0 {
            c.fill_rect(
                rect(cx - half * cell, cy + row * cell, 2 * half * cell, cell),
                grey,
            );
        }
    }
}

/// A small picture from rows of `#` (ink), `+` (dark), `-` (light), `o` (paper) and
/// anything else for nothing, each dot `scale` screen dots.
pub fn sprite(c: &mut Canvas, rows: &[&str], x: i32, y: i32, scale: i32) {
    for (j, row) in rows.iter().enumerate() {
        for (i, ch) in row.bytes().enumerate() {
            let grey = match ch {
                b'#' => INK,
                b'+' => 85,
                b'-' => 170,
                b'o' => PAPER,
                _ => continue,
            };
            c.fill_rect(
                rect(x + i as i32 * scale, y + j as i32 * scale, scale, scale),
                grey,
            );
        }
    }
}

pub fn sprite_size(rows: &[&str], scale: i32) -> (i32, i32) {
    (
        rows.first().map_or(0, |r| r.len()) as i32 * scale,
        rows.len() as i32 * scale,
    )
}

/// The figure of the practice room, waving.
pub const HERO: [&str; 12] = [
    "  ######  # ",
    " ######## # ",
    " #--##--# # ",
    " #-#--#-### ",
    " #------#   ",
    "  #-##-#    ",
    " ########   ",
    "#+######    ",
    "#+#+++##    ",
    "  #+++#     ",
    "  ## ##     ",
    " ### ###    ",
];

/// A game cartridge.
pub const CART: [&str; 12] = [
    " ########## ",
    "#----------#",
    "#-########-#",
    "#-#oooooo#-#",
    "#-#o++++o#-#",
    "#-#o++++o#-#",
    "#-#oooooo#-#",
    "#-########-#",
    "#----------#",
    "#--#-#-#-#-#",
    "#--#-#-#-#-#",
    " ########## ",
];

pub const HEART: [&str; 7] = [
    " ## ## ", "#######", "#o#####", "#######", " ##### ", "  ###  ", "   #   ",
];

pub const STAR: [&str; 7] = [
    "   #   ", "   #   ", "#######", " ##### ", "  ###  ", " ## ## ", "##   ##",
];

/// A cross: the way out.
pub const CROSS: [&str; 7] = [
    "##   ##", "### ###", " ##### ", "  ###  ", " ##### ", "### ###", "##   ##",
];

/// An exclamation mark in a box: something to tell.
pub const ALERT: [&str; 9] = [
    " ####### ",
    "#########",
    "####o####",
    "####o####",
    "####o####",
    "#########",
    "####o####",
    "#########",
    " ####### ",
];

/// A round, puffed-up letter: its thin strokes grown by a round dot `puff` wide all round,
/// in a rim of `rim` that keeps it apart from the letter it leans on. `x, y`: its top left.
#[allow(clippy::too_many_arguments)]
pub fn bubble(c: &mut Canvas, l: &str, x: i32, y: i32, size: i32, puff: i32, rim: u8, grey: u8) {
    let (w, h) = (width_of(l, size, false), 7 * size);
    let mut t = Canvas::new(w as u32, h as u32);
    t.fill(PAPER);
    text_of(&mut t, l, 0, 0, size, INK, false);
    let ink: Vec<(i32, i32)> = (0..h)
        .flat_map(|r| (0..w).map(move |q| (q, r)))
        .filter(|(q, r)| t.pixels[(r * w + q) as usize] == INK)
        .collect();
    // The rim: a dot wide on small letters, thicker on big ones.
    let edge = ((puff + 1) / 3).max(1);
    for (r, colour) in [(puff + edge, rim), (puff, grey)] {
        for &(q, row) in &ink {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx * dx + dy * dy <= r * r + r / 2 {
                        let (px, py) = (x + puff + q + dx, y + puff + row + dy);
                        if px >= 0 && py >= 0 && (px as u32) < c.width && (py as u32) < c.height {
                            c.pixels[py as usize * c.width as usize + px as usize] = colour;
                        }
                    }
                }
            }
        }
    }
}

/// `s` leaning forward: drawn upright apart, then each row moved right by a third of its
/// height above the bottom.
pub fn slanted(c: &mut Canvas, s: &str, x: i32, y: i32, size: i32, grey: u8, bold: bool) {
    let h = 7 * size;
    let w = width_of(s, size, bold);
    let mut t = Canvas::new(w as u32, h as u32);
    t.fill(0x7F);
    text_of(&mut t, s, 0, 0, size, grey, bold);
    for row in 0..h {
        let shift = (h - 1 - row) / 3;
        for col in 0..w {
            let v = t.pixels[(row * w + col) as usize];
            if v != 0x7F {
                let (px, py) = (x + col + shift, y + row);
                if px >= 0 && py >= 0 && (px as u32) < c.width && (py as u32) < c.height {
                    c.pixels[py as usize * c.width as usize + px as usize] = v;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_broken_at_spaces_and_cut_with_dots() {
        assert_eq!(wrap("one two three", 7, 9), ["one two", "three"]);
        assert_eq!(wrap("abcdefghij kl", 4, 9), ["abcd", "efgh", "ij", "kl"]);
        assert_eq!(wrap("one two three four", 7, 2), ["one two", "thre..."]);
        assert!(wrap("", 5, 3).is_empty());
    }

    #[test]
    fn every_letter_has_a_shape() {
        for ch in ('!'..='~').chain("×·▶◀♥★".chars()) {
            assert!(glyph(ch).iter().any(|r| *r != 0), "{ch}");
        }
        assert_eq!(glyph('é'), glyph('e'));
        assert_eq!(glyph('’'), glyph('\''));
        assert_eq!(glyph('語'), glyph('?'));
        assert_eq!(width("AB", 2), 22);
    }

    #[test]
    fn small_pictures_are_square_cornered() {
        for rows in [
            &HERO[..],
            &CART[..],
            &HEART[..],
            &STAR[..],
            &CROSS[..],
            &ALERT[..],
        ] {
            assert!(rows.iter().all(|r| r.len() == rows[0].len()));
        }
    }
}
