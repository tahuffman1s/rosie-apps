//! Editor: a `Buffer` plus soft-wrap layout, viewport and dirty-line tracking.
//!
//! The UI owns the font: it passes a `measure(char) -> width` closure and the viewport size
//! in visual lines. After each action it calls `take_dirty()` to learn which on-screen rows
//! need redrawing (for e-ink partial refresh) and `row(i)` to fetch what to draw.

use crate::buffer::Buffer;
use crate::markdown::LineKind;
use crate::wrap::Layout;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

pub type Measure = Box<dyn Fn(char) -> f32>;

/// What to draw for one on-screen row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Index of the visual line in the whole document.
    pub visual: usize,
    pub text: String,
    pub kind: LineKind,
    /// True for the first visual line of a logical line (continuations are not).
    pub first: bool,
    /// Cursor column (chars) in this row, if the cursor is here.
    pub cursor_col: Option<usize>,
    /// Selected column range (chars) in this row.
    pub selection: Option<(usize, usize)>,
}

pub struct Editor {
    buf: Buffer,
    width: f32,
    measure: Measure,
    layout: Layout,
    kinds: Vec<LineKind>, // per logical line
    layout_rev: u64,
    top: usize,
    rows: usize,
    shown: Vec<Option<u64>>,
    force_all: bool,
}

impl Editor {
    pub fn new(text: &str, width: f32, rows: usize, measure: Measure) -> Editor {
        let buf = Buffer::new(text);
        let mut e = Editor {
            buf,
            width,
            measure,
            layout: Layout::default(),
            kinds: Vec::new(),
            layout_rev: u64::MAX,
            top: 0,
            rows: rows.max(1),
            shown: Vec::new(),
            force_all: true,
        };
        e.sync();
        e
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buf
    }
    pub fn layout(&self) -> &Layout {
        &self.layout
    }
    pub fn top(&self) -> usize {
        self.top
    }
    pub fn rows(&self) -> usize {
        self.rows
    }
    pub fn text(&self) -> String {
        self.buf.text()
    }

    /// Rebuild layout and classification if the text changed.
    fn sync(&mut self) {
        if self.layout_rev != self.buf.revision() {
            self.layout = Layout::new(self.buf.chars(), self.width, &*self.measure);
            let s = self.buf.text();
            self.kinds = crate::markdown::classify_document(&s);
            self.layout_rev = self.buf.revision();
        }
    }

    fn cursor_visual(&self) -> (usize, usize) {
        self.layout.pos_to_visual(self.buf.cursor())
    }

    fn max_top(&self) -> usize {
        self.layout.len().saturating_sub(1)
    }

    /// Scroll minimally so the cursor row is visible.
    fn follow_cursor(&mut self) {
        self.sync();
        let (v, _) = self.cursor_visual();
        if v < self.top {
            self.top = v;
        } else if v >= self.top + self.rows {
            self.top = v + 1 - self.rows;
        }
        self.top = self.top.min(self.max_top());
    }

    // ---- configuration ----

    pub fn set_viewport_rows(&mut self, rows: usize) {
        self.rows = rows.max(1);
        self.follow_cursor();
    }
    pub fn set_width(&mut self, width: f32) {
        self.width = width;
        self.layout_rev = u64::MAX;
        self.force_all = true;
        self.follow_cursor();
    }
    /// Call when the font changed.
    pub fn set_measure(&mut self, measure: Measure) {
        self.measure = measure;
        self.layout_rev = u64::MAX;
        self.force_all = true;
        self.follow_cursor();
    }
    /// Force a full redraw on the next `take_dirty`.
    pub fn invalidate(&mut self) {
        self.force_all = true;
    }

    // ---- scrolling ----

    /// Scroll the view by `n` visual lines (cursor unchanged, may go off-screen).
    pub fn scroll_by(&mut self, n: isize) {
        self.sync();
        self.top = (self.top as isize + n).clamp(0, self.max_top() as isize) as usize;
    }
    /// Scroll by one page (rows - 1 lines of overlap), moving the cursor with it.
    pub fn page(&mut self, dir: isize, extend: bool) {
        let step = (self.rows.saturating_sub(1).max(1)) as isize * dir.signum();
        let old_top = self.top;
        self.move_visual(step, extend);
        // keep the cursor at the same screen row when possible
        self.top = (old_top as isize + step).clamp(0, self.max_top() as isize) as usize;
        self.follow_cursor();
    }

    // ---- movement ----

    pub fn move_left(&mut self, extend: bool) {
        self.buf.move_left(extend);
        self.follow_cursor();
    }
    pub fn move_right(&mut self, extend: bool) {
        self.buf.move_right(extend);
        self.follow_cursor();
    }
    pub fn move_word_left(&mut self, extend: bool) {
        self.buf.move_word_left(extend);
        self.follow_cursor();
    }
    pub fn move_word_right(&mut self, extend: bool) {
        self.buf.move_word_right(extend);
        self.follow_cursor();
    }
    pub fn move_doc_start(&mut self, extend: bool) {
        self.buf.move_doc_start(extend);
        self.follow_cursor();
    }
    pub fn move_doc_end(&mut self, extend: bool) {
        self.buf.move_doc_end(extend);
        self.follow_cursor();
    }
    /// Start of the visual line.
    pub fn move_home(&mut self, extend: bool) {
        self.sync();
        let (v, _) = self.cursor_visual();
        let p = self.layout.visual_to_pos(v, 0);
        self.buf.set_cursor(p, extend);
        self.follow_cursor();
    }
    /// End of the visual line (before the soft-wrap break, so it stays on this line).
    pub fn move_end(&mut self, extend: bool) {
        self.sync();
        let (v, _) = self.cursor_visual();
        let l = self.layout.lines[v];
        let last = v + 1 == self.layout.len() || self.layout.lines[v + 1].logical != l.logical;
        let p = if last || l.end == l.start {
            l.end
        } else {
            l.end - 1
        };
        self.buf.set_cursor(p, extend);
        self.follow_cursor();
    }
    pub fn move_up(&mut self, extend: bool) {
        self.move_visual(-1, extend);
    }
    pub fn move_down(&mut self, extend: bool) {
        self.move_visual(1, extend);
    }

    /// Move by `n` visual lines keeping the horizontal pixel position.
    fn move_visual(&mut self, n: isize, extend: bool) {
        self.sync();
        let (v, col) = self.cursor_visual();
        let goal = self.buf.goal_col().unwrap_or(col);
        let target = (v as isize + n).clamp(0, self.layout.len() as isize - 1) as usize;
        let p = self.layout.visual_to_pos(target, goal);
        // stay left of a soft-wrap boundary so the cursor does not hop down a line
        let l = self.layout.lines[target];
        let soft =
            target + 1 < self.layout.len() && self.layout.lines[target + 1].logical == l.logical;
        let p = if soft && p == l.end && l.end > l.start {
            l.end - 1
        } else {
            p
        };
        self.buf.set_cursor_keep_goal(p, extend);
        self.buf.set_goal_col(Some(goal));
        self.follow_cursor();
    }

    /// Place the cursor from a tap at on-screen row `row` and pixel x.
    pub fn tap(&mut self, row: usize, x: f32, extend: bool) {
        self.sync();
        let v = (self.top + row).min(self.layout.len() - 1);
        let p = self
            .layout
            .visual_x_to_pos(self.buf.chars(), v, x, &*self.measure);
        self.buf.set_cursor(p, extend);
        self.follow_cursor();
    }

    pub fn set_cursor(&mut self, pos: usize, extend: bool) {
        self.buf.set_cursor(pos, extend);
        self.follow_cursor();
    }

    pub fn select_all(&mut self) {
        self.buf.select_all();
    }

    // ---- editing ----

    pub fn insert_char(&mut self, c: char) {
        self.buf.insert_char(c);
        self.follow_cursor();
    }
    pub fn insert_str(&mut self, s: &str) {
        self.buf.insert_str(s);
        self.follow_cursor();
    }
    pub fn newline(&mut self) {
        self.buf.newline();
        self.follow_cursor();
    }
    pub fn backspace(&mut self) {
        self.buf.backspace();
        self.follow_cursor();
    }
    pub fn delete_forward(&mut self) {
        self.buf.delete_forward();
        self.follow_cursor();
    }
    pub fn undo(&mut self) -> bool {
        let r = self.buf.undo();
        self.follow_cursor();
        r
    }
    pub fn redo(&mut self) -> bool {
        let r = self.buf.redo();
        self.follow_cursor();
        r
    }
    pub fn is_modified(&self) -> bool {
        self.buf.is_modified()
    }
    pub fn mark_saved(&mut self) {
        self.buf.mark_saved();
    }

    // ---- what to show ----

    /// Build the row to draw for on-screen row `i` (0-based from the viewport top), or
    /// None past the end of the document.
    pub fn row(&self, i: usize) -> Option<Row> {
        let v = self.top + i;
        let l = *self.layout.lines.get(v)?;
        let chars = self.buf.chars();
        let cur = self.buf.cursor();
        let (cv, ccol) = self.layout.pos_to_visual(cur);
        let selection = self.buf.selection().and_then(|(a, b)| {
            let (s, e) = (a.max(l.start), b.min(l.end));
            // include the newline as a one-column highlight stub when selected through it
            if s < e || (a <= l.end && b > l.end && l.end == l.start) {
                Some((s - l.start, e.max(s) - l.start))
            } else {
                None
            }
        });
        Some(Row {
            visual: v,
            text: chars[l.start..l.end].iter().collect(),
            kind: self
                .kinds
                .get(l.logical)
                .copied()
                .unwrap_or(LineKind::Paragraph),
            first: l.first,
            cursor_col: (cv == v).then_some(ccol),
            selection,
        })
    }

    /// All rows currently in the viewport.
    pub fn view(&self) -> Vec<Row> {
        (0..self.rows).map_while(|i| self.row(i)).collect()
    }

    fn row_hash(&self, i: usize) -> Option<u64> {
        let r = self.row(i)?;
        let mut h = DefaultHasher::new();
        r.text.hash(&mut h);
        r.cursor_col.hash(&mut h);
        r.selection.hash(&mut h);
        format!("{:?}", r.kind).hash(&mut h);
        r.first.hash(&mut h);
        Some(h.finish())
    }

    /// On-screen rows (0-based) that differ from what was reported last time. Rows that
    /// became empty (past the document end) are included. The first call, and the first
    /// after a width/font change or `invalidate`, reports every row.
    pub fn take_dirty(&mut self) -> Vec<usize> {
        self.sync();
        let now: Vec<Option<u64>> = (0..self.rows).map(|i| self.row_hash(i)).collect();
        let all = self.force_all || self.shown.len() != now.len();
        let dirty = (0..now.len())
            .filter(|&i| all || self.shown[i] != now[i])
            .collect();
        self.shown = now;
        self.force_all = false;
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ed(text: &str, width: f32, rows: usize) -> Editor {
        Editor::new(text, width, rows, Box::new(|_| 1.0))
    }

    #[test]
    fn initial_dirty_all_then_clean() {
        let mut e = ed("a\nb", 10.0, 4);
        assert_eq!(e.take_dirty(), vec![0, 1, 2, 3]);
        assert!(e.take_dirty().is_empty());
    }

    #[test]
    fn typing_dirties_only_its_row() {
        let mut e = ed("one\ntwo\nthree", 20.0, 5);
        e.take_dirty();
        e.move_down(false);
        // cursor left row 0 and entered row 1
        assert_eq!(e.take_dirty(), vec![0, 1]);
        e.insert_char('X');
        assert_eq!(e.take_dirty(), vec![1]);
        assert_eq!(e.row(1).unwrap().text, "Xtwo");
    }

    #[test]
    fn newline_dirties_following_rows() {
        let mut e = ed("a\nb\nc", 20.0, 5);
        e.take_dirty();
        e.newline();
        e.take_dirty();
        e.move_doc_start(false);
        e.take_dirty();
        e.newline();
        let d = e.take_dirty();
        assert!(d.contains(&0) && d.contains(&1) && d.contains(&4));
    }

    #[test]
    fn scrolls_to_follow_cursor() {
        let text: String = (0..20).map(|i| format!("l{i}\n")).collect();
        let mut e = ed(&text, 10.0, 5);
        assert_eq!(e.top(), 0);
        e.move_doc_end(false);
        assert_eq!(e.top(), 20 + 1 - 5);
        e.move_doc_start(false);
        assert_eq!(e.top(), 0);
        for _ in 0..7 {
            e.move_down(false);
        }
        assert_eq!(e.top(), 3);
        e.take_dirty();
        e.move_down(false);
        assert_eq!(e.top(), 4);
        assert_eq!(e.take_dirty(), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn identical_rows_not_dirty_on_scroll() {
        let mut e = ed(&"x\n".repeat(30), 10.0, 5);
        e.take_dirty();
        e.scroll_by(3);
        assert_eq!(e.top(), 3);
        // only the cursor row (row 0 before) changes; the rest are identical blank-ish rows
        assert_eq!(e.take_dirty(), vec![0]);
    }

    #[test]
    fn paging() {
        let text: String = (0..50).map(|i| format!("l{i}\n")).collect();
        let mut e = ed(&text, 10.0, 10);
        e.page(1, false);
        assert_eq!(e.top(), 9);
        assert_eq!(e.buffer().line_col(e.buffer().cursor()).0, 9);
        e.page(1, false);
        assert_eq!(e.top(), 18);
        e.page(-1, false);
        assert_eq!(e.top(), 9);
        e.page(-1, false);
        e.page(-1, false);
        assert_eq!(e.top(), 0);
    }

    #[test]
    fn visual_up_down_within_wrapped_line() {
        let mut e = ed("hello world foo", 8.0, 5); // "hello " "world " "foo"
        e.tap(0, 3.2, false);
        assert_eq!(e.buffer().cursor(), 3);
        e.move_down(false);
        assert_eq!(e.buffer().cursor(), 9);
        e.move_down(false);
        assert_eq!(e.buffer().cursor(), 15); // clamped to end of last line
        e.move_up(false);
        assert_eq!(e.buffer().cursor(), 9); // goal column 3 preserved
    }

    #[test]
    fn end_stays_on_visual_line() {
        let mut e = ed("hello world foo", 8.0, 5);
        e.move_end(false);
        assert_eq!(e.buffer().cursor(), 5);
        assert_eq!(e.layout().pos_to_visual(5).0, 0);
        e.move_down(false);
        e.move_home(false);
        assert_eq!(e.buffer().cursor(), 6);
    }

    #[test]
    fn rewrap_on_width_change() {
        let mut e = ed("hello world", 20.0, 3);
        assert_eq!(e.layout().len(), 1);
        e.take_dirty();
        e.set_width(6.0);
        assert_eq!(e.layout().len(), 2);
        assert_eq!(e.take_dirty(), vec![0, 1, 2]);
    }

    #[test]
    fn row_model_kinds_and_selection() {
        let mut e = ed("# Title\n- item\nplain", 20.0, 5);
        let v = e.view();
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].kind, LineKind::Heading(1));
        assert!(matches!(v[1].kind, LineKind::ListItem { .. }));
        assert_eq!(v[0].cursor_col, Some(0));
        e.move_word_right(true);
        assert_eq!(e.row(0).unwrap().selection, Some((0, 7)));
        e.move_doc_end(true);
        assert_eq!(e.row(2).unwrap().selection, Some((0, 5)));
        assert_eq!(e.row(1).unwrap().selection, Some((0, 6)));
    }

    #[test]
    fn continuation_rows_inherit_kind() {
        let e = ed("# aaa bbb ccc", 5.0, 5);
        let v = e.view();
        assert!(v.len() > 1);
        assert!(v.iter().all(|r| r.kind == LineKind::Heading(1)));
        assert!(v[0].first && !v[1].first);
    }

    #[test]
    fn undo_follows_cursor() {
        let mut e = ed("", 10.0, 3);
        e.insert_str("abc");
        e.newline();
        e.insert_char('d');
        assert!(e.undo());
        assert!(e.undo());
        assert_eq!(e.text(), "abc");
        assert!(e.redo());
        assert_eq!(e.text(), "abc\n");
        assert!(e.is_modified());
    }
}
