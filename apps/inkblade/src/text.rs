//! Letters in square dots, black or white only, so that what they are on can go to the
//! panel in its quickest mode (the same letters as Inkboy's).

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::Rect;

use crate::font::GLYPHS;

/// Dots from one letter to the next; a letter is [`CAP`] dots high.
pub const ADVANCE: i32 = 6;
pub const CAP: i32 = 7;

/// Which of the font's letters `ch` is.
pub fn index(ch: char) -> usize {
    match ch {
        ' '..='~' => ch as usize - 32,
        '\u{d7}' => 95,
        '\u{b7}' => 96,
        '\u{25b6}' => 97,
        '\u{25c0}' => 98,
        '\u{2665}' => 99,
        '\u{2605}' => 100,
        _ => '?' as usize - 32,
    }
}

fn glyph(ch: char) -> &'static [u8; 8] {
    &GLYPHS[index(ch)]
}

pub fn width(s: &str, scale: i32) -> i32 {
    let n = s.chars().count() as i32;
    (n * ADVANCE - (n > 0) as i32) * scale
}

/// One line with its top left corner at (x, y); every dot of the letters `scale` panel
/// dots square, doubled sideways (bold).
pub fn line(c: &mut Canvas, s: &str, x: i32, y: i32, scale: i32, grey: u8) {
    let mut gx = x;
    for ch in s.chars() {
        for (row, bits) in glyph(ch).iter().enumerate() {
            let bits = (*bits as u16) << 1 | *bits as u16;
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
        gx += ADVANCE * scale;
    }
}

/// A line in the middle of `r`.
pub fn mid(c: &mut Canvas, s: &str, r: Rect, scale: i32, grey: u8) {
    let x = r.x + (r.w as i32 - width(s, scale)) / 2;
    let y = r.y + (r.h as i32 - CAP * scale) / 2;
    line(c, s, x, y, scale, grey);
}

/// Text broken into lines of at most `cols` letters, at spaces where it can.
pub fn wrap(s: &str, cols: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for para in s.lines() {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let mut word: String = word.to_string();
            while word.chars().count() > cols {
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                let head: String = word.chars().take(cols).collect();
                word = word.chars().skip(cols).collect();
                lines.push(head);
            }
            if line.chars().count() + word.chars().count() + (!line.is_empty()) as usize > cols {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&word);
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_keeps_every_word() {
        let w = wrap(
            "W_GetNumForName: PLAYPAL not found! and a_very_long_word_indeed",
            12,
        );
        assert!(w.iter().all(|l| l.chars().count() <= 12), "{w:?}");
        assert_eq!(
            w.concat().replace(' ', ""),
            "W_GetNumForName:PLAYPALnotfound!anda_very_long_word_indeed"
        );
    }
}
