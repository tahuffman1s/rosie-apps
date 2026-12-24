//! Soft wrap and the mapping between buffer positions and visual lines.
//! Positions are char indices into the buffer.

/// One visual (wrapped) line: the chars `start..end` of the buffer, never including '\n'.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualLine {
    pub start: usize,
    pub end: usize,
    /// Index of the logical (newline-delimited) line.
    pub logical: usize,
    /// True for the first visual line of its logical line.
    pub first: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub lines: Vec<VisualLine>,
    /// Total chars of the text the layout was built from.
    pub len: usize,
}

impl Layout {
    /// Wrap `text` to `width` using `measure` (width of one char). Breaks after spaces
    /// where possible; words wider than the line are broken mid-word. Every line holds at
    /// least one char so the layout always progresses.
    pub fn new(text: &[char], width: f32, measure: &dyn Fn(char) -> f32) -> Layout {
        let mut lines = Vec::new();
        let mut logical = 0;
        let mut i = 0;
        let n = text.len();
        loop {
            let mut e = i;
            while e < n && text[e] != '\n' {
                e += 1;
            }
            wrap_logical(text, i, e, width, measure, logical, &mut lines);
            if e >= n {
                break;
            }
            i = e + 1;
            logical += 1;
        }
        Layout { lines, len: n }
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Visual line index and char column of buffer position `pos`. A position at a soft
    /// wrap boundary belongs to the start of the next visual line.
    pub fn pos_to_visual(&self, pos: usize) -> (usize, usize) {
        let pos = pos.min(self.len);
        // last line with start <= pos
        let idx = self
            .lines
            .partition_point(|l| l.start <= pos)
            .saturating_sub(1);
        let l = self.lines[idx];
        (idx, pos.saturating_sub(l.start).min(l.end - l.start))
    }

    /// Buffer position for visual line `line` (clamped) and char column `col` (clamped to
    /// the line end).
    pub fn visual_to_pos(&self, line: usize, col: usize) -> usize {
        let l = self.lines[line.min(self.lines.len() - 1)];
        l.start + col.min(l.end - l.start)
    }

    /// Like `visual_to_pos` but picks the column whose left edge is nearest to pixel `x`.
    pub fn visual_x_to_pos(
        &self,
        text: &[char],
        line: usize,
        x: f32,
        measure: &dyn Fn(char) -> f32,
    ) -> usize {
        let l = self.lines[line.min(self.lines.len() - 1)];
        let mut acc = 0.0;
        for (p, c) in text.iter().enumerate().take(l.end).skip(l.start) {
            let w = measure(*c);
            if x < acc + w / 2.0 {
                return p;
            }
            acc += w;
        }
        l.end
    }

    /// X offset of `pos` within its visual line.
    pub fn pos_x(&self, text: &[char], pos: usize, measure: &dyn Fn(char) -> f32) -> f32 {
        let (v, _) = self.pos_to_visual(pos);
        let l = self.lines[v];
        text[l.start..pos.min(l.end)]
            .iter()
            .map(|c| measure(*c))
            .sum()
    }
}

fn wrap_logical(
    text: &[char],
    start: usize,
    end: usize,
    width: f32,
    measure: &dyn Fn(char) -> f32,
    logical: usize,
    out: &mut Vec<VisualLine>,
) {
    if start == end {
        out.push(VisualLine {
            start,
            end,
            logical,
            first: true,
        });
        return;
    }
    let mut ls = start;
    let mut first = true;
    while ls < end {
        let mut w = 0.0;
        let mut p = ls;
        let mut last_break = None; // position after a space
        while p < end {
            let cw = measure(text[p]);
            if w + cw > width && p > ls {
                break;
            }
            w += cw;
            p += 1;
            if text[p - 1] == ' ' {
                last_break = Some(p);
            }
        }
        let mut le = p;
        if p < end {
            // overflowed: prefer breaking after the last space (unless the char at p is
            // itself a space, which can hang at the line end)
            if text[p] == ' ' {
                le = p + 1;
            } else if let Some(b) = last_break {
                le = b;
            }
        }
        out.push(VisualLine {
            start: ls,
            end: le,
            logical,
            first,
        });
        first = false;
        ls = le;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }
    fn m(_: char) -> f32 {
        1.0
    }
    fn texts(l: &Layout, t: &[char]) -> Vec<String> {
        l.lines
            .iter()
            .map(|v| t[v.start..v.end].iter().collect())
            .collect()
    }

    #[test]
    fn wraps_at_spaces() {
        let t = chars("hello world foo");
        let l = Layout::new(&t, 8.0, &m);
        assert_eq!(texts(&l, &t), vec!["hello ", "world ", "foo"]);
    }

    #[test]
    fn long_word_breaks() {
        let t = chars("abcdefghij");
        let l = Layout::new(&t, 4.0, &m);
        assert_eq!(texts(&l, &t), vec!["abcd", "efgh", "ij"]);
    }

    #[test]
    fn newlines_and_empty() {
        let t = chars("a\n\nb\n");
        let l = Layout::new(&t, 10.0, &m);
        assert_eq!(texts(&l, &t), vec!["a", "", "b", ""]);
        assert_eq!(l.lines[3].logical, 3);
        assert!(l.lines.iter().all(|v| v.first));
    }

    #[test]
    fn empty_text_has_one_line() {
        let l = Layout::new(&[], 5.0, &m);
        assert_eq!(l.len(), 1);
        assert_eq!(l.pos_to_visual(0), (0, 0));
    }

    #[test]
    fn variable_width() {
        let t = chars("iiiiWW");
        let w = |c: char| if c == 'W' { 3.0 } else { 1.0 };
        let l = Layout::new(&t, 5.0, &w);
        assert_eq!(texts(&l, &t), vec!["iiii", "W", "W"]);
    }

    #[test]
    fn pos_mapping_roundtrip() {
        let t = chars("hello world foo\nbar");
        let l = Layout::new(&t, 8.0, &m);
        for p in 0..=t.len() {
            let (v, c) = l.pos_to_visual(p);
            assert_eq!(l.visual_to_pos(v, c), p, "pos {p}");
        }
        // boundary belongs to next line
        assert_eq!(l.pos_to_visual(6), (1, 0));
        // end of text
        assert_eq!(l.pos_to_visual(t.len()), (3, 3));
        // clamping
        assert_eq!(l.visual_to_pos(0, 99), 6);
        assert_eq!(l.visual_to_pos(99, 0), 16);
    }

    #[test]
    fn x_mapping() {
        let t = chars("abcd");
        let l = Layout::new(&t, 10.0, &m);
        assert_eq!(l.visual_x_to_pos(&t, 0, 0.0, &m), 0);
        assert_eq!(l.visual_x_to_pos(&t, 0, 1.6, &m), 2);
        assert_eq!(l.visual_x_to_pos(&t, 0, 50.0, &m), 4);
        assert_eq!(l.pos_x(&t, 3, &m), 3.0);
    }
}
