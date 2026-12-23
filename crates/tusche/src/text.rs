//! Text measured and broken into lines. Drawing it is [`Canvas::text`](crate::Canvas::text).

#[allow(unused_imports)]
use crate::prelude::*;

use crate::canvas::Style;
use crate::font::Font;

/// How wide a line of text is, in panel dots.
pub fn width(font: &Font, s: &str, style: Style) -> i32 {
    let n = s.chars().count() as i32;
    (n * (font.advance + style.spacing) - (n > 0) as i32) * style.scale
}

/// Text broken into lines of at most `cols` letters, at spaces where it can; a line break
/// in the text is kept. A word longer than a line is cut.
pub fn wrap(s: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(1);
    let mut lines = Vec::new();
    for para in s.lines() {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let mut word: String = word.to_string();
            while word.chars().count() > cols {
                if !line.is_empty() {
                    lines.push(core::mem::take(&mut line));
                }
                let head: String = word.chars().take(cols).collect();
                word = word.chars().skip(cols).collect();
                lines.push(head);
            }
            if line.chars().count() + word.chars().count() + (!line.is_empty()) as usize > cols {
                lines.push(core::mem::take(&mut line));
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

/// Text as one paragraph in lines of at most `cols` letters and at most `most` lines:
/// what does not fit ends in three dots.
pub fn wrap_cut(s: &str, cols: usize, most: usize) -> Vec<String> {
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
                lines.push(core::mem::take(&mut line));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Canvas, Ink, Rect};

    #[test]
    fn text_is_broken_at_spaces_and_cut_with_dots() {
        assert_eq!(wrap_cut("one two three", 7, 9), ["one two", "three"]);
        assert_eq!(
            wrap_cut("abcdefghij kl", 4, 9),
            ["abcd", "efgh", "ij", "kl"]
        );
        assert_eq!(wrap_cut("one two three four", 7, 2), ["one two", "thre..."]);
        assert!(wrap_cut("", 5, 3).is_empty());
        let w = wrap(
            "W_GetNumForName: PLAYPAL not found! and a_very_long_word_indeed",
            12,
        );
        assert!(w.iter().all(|l| l.chars().count() <= 12), "{w:?}");
        assert_eq!(
            w.concat().replace(' ', ""),
            "W_GetNumForName:PLAYPALnotfound!anda_very_long_word_indeed"
        );
        assert_eq!(wrap("a\n\nb", 5), ["a", "", "b"]);
    }

    #[test]
    fn letters_are_drawn_dot_for_dot() {
        let f = Font::ink();
        assert_eq!(width(&f, "AB", Style::new(2)), 22);
        assert_eq!(width(&f, "AB", Style::bold(2).spaced(1)), 26);
        assert_eq!(width(&f, "", Style::new(2)), 0);
        let mut c = Canvas::new(60, 30);
        c.fill(Ink::White);
        // An "I" is three dots, five times one, and three: eleven, each 2 by 2.
        c.text(&f, "I", 4, 4, Style::new(2), Ink::Black);
        assert_eq!(c.pixels().iter().filter(|p| **p == 0).count(), 11 * 4);
        // Bold: every dot doubled sideways (runs of three become four, of one two).
        c.fill(Ink::White);
        c.text(&f, "I", 4, 4, Style::bold(2), Ink::Black);
        assert_eq!(
            c.pixels().iter().filter(|p| **p == 0).count(),
            (4 + 2 * 5 + 4) * 4
        );
        // In the middle of a box.
        c.fill(Ink::White);
        c.text_mid(&f, "I", Rect::new(0, 0, 60, 30), Style::new(2), Ink::Black);
        let xs: Vec<usize> = (0..60)
            .filter(|x| (0..30).any(|y| c.pixels()[y * 60 + x] == 0))
            .collect();
        assert_eq!((xs[0], xs[xs.len() - 1]), (27, 32));
    }
}
