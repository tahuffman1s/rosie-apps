//! Text buffer for an on-screen-keyboard editor: cursor, selection, undo/redo.
//! Positions are char indices. Movement is by logical line; visual-line movement lives
//! in `Editor`, which knows the wrap layout.

#[derive(Debug, Clone)]
struct Edit {
    pos: usize,
    removed: Vec<char>,
    inserted: Vec<char>,
    cursor_before: usize,
    cursor_after: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Type,
    Other,
}

#[derive(Debug, Clone)]
pub struct Buffer {
    text: Vec<char>,
    cursor: usize,
    anchor: Option<usize>,
    /// Desired column for vertical movement.
    goal_col: Option<usize>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    last_kind: Option<Kind>,
    /// Undo depth at last `mark_saved`; None if that state is no longer reachable.
    saved_depth: Option<usize>,
    /// Bumped on every text change.
    revision: u64,
}

const MAX_UNDO: usize = 500;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Buffer {
    pub fn new(text: &str) -> Buffer {
        Buffer {
            text: text.chars().collect(),
            cursor: 0,
            anchor: None,
            goal_col: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_kind: None,
            saved_depth: Some(0),
            revision: 0,
        }
    }

    pub fn chars(&self) -> &[char] {
        &self.text
    }
    pub fn text(&self) -> String {
        self.text.iter().collect()
    }
    pub fn len(&self) -> usize {
        self.text.len()
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn is_modified(&self) -> bool {
        self.saved_depth != Some(self.undo.len())
    }
    pub fn mark_saved(&mut self) {
        self.saved_depth = Some(self.undo.len());
    }

    /// Number of logical lines (at least 1).
    pub fn line_count(&self) -> usize {
        self.text.iter().filter(|c| **c == '\n').count() + 1
    }

    /// (logical line, column) of a position.
    pub fn line_col(&self, pos: usize) -> (usize, usize) {
        let pos = pos.min(self.len());
        let mut line = 0;
        let mut start = 0;
        for (i, c) in self.text[..pos].iter().enumerate() {
            if *c == '\n' {
                line += 1;
                start = i + 1;
            }
        }
        (line, pos - start)
    }

    fn line_start(&self, pos: usize) -> usize {
        let mut p = pos.min(self.len());
        while p > 0 && self.text[p - 1] != '\n' {
            p -= 1;
        }
        p
    }
    fn line_end(&self, pos: usize) -> usize {
        let mut p = pos.min(self.len());
        while p < self.len() && self.text[p] != '\n' {
            p += 1;
        }
        p
    }

    // ---- selection ----

    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        if a == self.cursor {
            None
        } else {
            Some((a.min(self.cursor), a.max(self.cursor)))
        }
    }
    pub fn selected_text(&self) -> Option<String> {
        self.selection()
            .map(|(a, b)| self.text[a..b].iter().collect())
    }
    pub fn clear_selection(&mut self) {
        self.anchor = None;
    }
    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.len();
        self.goal_col = None;
    }

    fn begin_move(&mut self, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.last_kind = None;
    }

    // ---- movement (all take `extend` to grow the selection) ----

    pub fn set_cursor(&mut self, pos: usize, extend: bool) {
        self.begin_move(extend);
        self.cursor = pos.min(self.len());
        self.goal_col = None;
    }

    /// Move to `pos` keeping the goal column (used by visual up/down).
    pub(crate) fn set_cursor_keep_goal(&mut self, pos: usize, extend: bool) {
        let g = self.goal_col;
        self.set_cursor(pos, extend);
        self.goal_col = g;
    }
    pub(crate) fn goal_col(&self) -> Option<usize> {
        self.goal_col
    }
    pub(crate) fn set_goal_col(&mut self, g: Option<usize>) {
        self.goal_col = g;
    }

    pub fn move_left(&mut self, extend: bool) {
        // collapsing a selection without extending jumps to its edge
        if !extend {
            if let Some((a, _)) = self.selection() {
                self.set_cursor(a, false);
                return;
            }
        }
        self.set_cursor(self.cursor.saturating_sub(1), extend);
    }
    pub fn move_right(&mut self, extend: bool) {
        if !extend {
            if let Some((_, b)) = self.selection() {
                self.set_cursor(b, false);
                return;
            }
        }
        self.set_cursor(self.cursor + 1, extend);
    }
    pub fn word_left_pos(&self) -> usize {
        let mut p = self.cursor;
        while p > 0 && !is_word(self.text[p - 1]) {
            p -= 1;
        }
        while p > 0 && is_word(self.text[p - 1]) {
            p -= 1;
        }
        p
    }
    pub fn word_right_pos(&self) -> usize {
        let mut p = self.cursor;
        while p < self.len() && !is_word(self.text[p]) {
            p += 1;
        }
        while p < self.len() && is_word(self.text[p]) {
            p += 1;
        }
        p
    }
    pub fn move_word_left(&mut self, extend: bool) {
        self.set_cursor(self.word_left_pos(), extend);
    }
    pub fn move_word_right(&mut self, extend: bool) {
        self.set_cursor(self.word_right_pos(), extend);
    }
    pub fn move_home(&mut self, extend: bool) {
        self.set_cursor(self.line_start(self.cursor), extend);
    }
    pub fn move_end(&mut self, extend: bool) {
        self.set_cursor(self.line_end(self.cursor), extend);
    }
    pub fn move_doc_start(&mut self, extend: bool) {
        self.set_cursor(0, extend);
    }
    pub fn move_doc_end(&mut self, extend: bool) {
        self.set_cursor(self.len(), extend);
    }

    /// Move `n` logical lines down (negative = up), keeping the goal column.
    pub fn move_lines(&mut self, n: isize, extend: bool) {
        let (line, col) = self.line_col(self.cursor);
        let goal = self.goal_col.unwrap_or(col);
        let total = self.line_count() as isize;
        let target = (line as isize + n).clamp(0, total - 1) as usize;
        let mut start = 0;
        let mut l = 0;
        while l < target {
            start = self.line_end(start) + 1;
            l += 1;
        }
        let end = self.line_end(start);
        let pos = start + goal.min(end - start);
        self.begin_move(extend);
        self.cursor = pos;
        self.goal_col = Some(goal);
    }
    pub fn move_up(&mut self, extend: bool) {
        self.move_lines(-1, extend);
    }
    pub fn move_down(&mut self, extend: bool) {
        self.move_lines(1, extend);
    }

    // ---- editing ----

    fn apply(
        &mut self,
        pos: usize,
        remove: usize,
        insert: &[char],
        kind: Kind,
        cursor_after: usize,
    ) {
        let removed: Vec<char> = self.text[pos..pos + remove].to_vec();
        let cursor_before = self.cursor;
        self.text.splice(pos..pos + remove, insert.iter().copied());
        self.cursor = cursor_after;
        self.anchor = None;
        self.goal_col = None;
        self.revision += 1;
        self.redo.clear();
        // coalesce runs of typed word chars
        if kind == Kind::Type && self.last_kind == Some(Kind::Type) {
            let unsaved = self.saved_depth != Some(self.undo.len());
            if let Some(last) = self.undo.last_mut() {
                if last.removed.is_empty()
                    && remove == 0
                    && last.pos + last.inserted.len() == pos
                    && unsaved
                {
                    last.inserted.extend_from_slice(insert);
                    last.cursor_after = cursor_after;
                    return;
                }
            }
        }
        self.undo.push(Edit {
            pos,
            removed,
            inserted: insert.to_vec(),
            cursor_before,
            cursor_after,
        });
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
            self.saved_depth = match self.saved_depth {
                Some(d) if d > 0 => Some(d - 1),
                _ => None,
            };
        }
        self.last_kind = Some(kind);
    }

    /// Replace the selection (if any) with `s`, else insert at the cursor.
    pub fn insert_str(&mut self, s: &str) {
        let ins: Vec<char> = s.chars().collect();
        if ins.is_empty() && self.selection().is_none() {
            return;
        }
        let (pos, rem) = match self.selection() {
            Some((a, b)) => (a, b - a),
            None => (self.cursor, 0),
        };
        let kind = if rem == 0 && ins.len() == 1 && is_word(ins[0]) {
            Kind::Type
        } else {
            Kind::Other
        };
        if kind == Kind::Other {
            self.last_kind = None;
        }
        let after = pos + ins.len();
        self.apply(pos, rem, &ins, kind, after);
    }
    pub fn insert_char(&mut self, c: char) {
        let mut b = [0u8; 4];
        self.insert_str(c.encode_utf8(&mut b));
    }
    pub fn newline(&mut self) {
        self.insert_char('\n');
    }

    fn delete_range(&mut self, a: usize, b: usize) {
        if a >= b {
            return;
        }
        self.last_kind = None;
        self.apply(a, b - a, &[], Kind::Other, a);
    }

    pub fn backspace(&mut self) {
        if let Some((a, b)) = self.selection() {
            self.delete_range(a, b);
        } else if self.cursor > 0 {
            self.delete_range(self.cursor - 1, self.cursor);
        }
    }
    pub fn delete_forward(&mut self) {
        if let Some((a, b)) = self.selection() {
            self.delete_range(a, b);
        } else if self.cursor < self.len() {
            self.delete_range(self.cursor, self.cursor + 1);
        }
    }
    pub fn delete_word_back(&mut self) {
        if let Some((a, b)) = self.selection() {
            self.delete_range(a, b);
        } else {
            self.delete_range(self.word_left_pos(), self.cursor);
        }
    }

    // ---- undo ----

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self) -> bool {
        let Some(e) = self.undo.pop() else {
            return false;
        };
        self.text
            .splice(e.pos..e.pos + e.inserted.len(), e.removed.iter().copied());
        self.cursor = e.cursor_before;
        self.after_history();
        self.redo.push(e);
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(e) = self.redo.pop() else {
            return false;
        };
        self.text
            .splice(e.pos..e.pos + e.removed.len(), e.inserted.iter().copied());
        self.cursor = e.cursor_after;
        self.after_history();
        self.undo.push(e);
        true
    }
    fn after_history(&mut self) {
        self.anchor = None;
        self.goal_col = None;
        self.last_kind = None;
        self.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> Buffer {
        let mut b = Buffer::new("");
        for c in s.chars() {
            b.insert_char(c);
        }
        b
    }

    #[test]
    fn insert_delete_newline() {
        let mut b = typed("ab");
        b.newline();
        b.insert_char('c');
        assert_eq!(b.text(), "ab\nc");
        assert_eq!(b.line_col(b.cursor()), (1, 1));
        b.backspace();
        b.backspace();
        assert_eq!(b.text(), "ab");
        b.move_doc_start(false);
        b.delete_forward();
        assert_eq!(b.text(), "b");
        b.backspace(); // at start: no-op
        assert_eq!(b.text(), "b");
    }

    #[test]
    fn unicode() {
        let mut b = typed("héllo");
        b.move_left(false);
        b.backspace();
        assert_eq!(b.text(), "hélo");
    }

    #[test]
    fn word_movement() {
        let mut b = Buffer::new("foo  bar_baz, qux");
        b.move_word_right(false);
        assert_eq!(b.cursor(), 3);
        b.move_word_right(false);
        assert_eq!(b.cursor(), 12);
        b.move_word_right(false);
        b.move_word_right(false);
        assert_eq!(b.cursor(), 17);
        b.move_word_left(false);
        assert_eq!(b.cursor(), 14);
        b.move_word_left(false);
        b.move_word_left(false);
        b.move_word_left(false);
        assert_eq!(b.cursor(), 0);
    }

    #[test]
    fn line_movement_goal_column() {
        let mut b = Buffer::new("abcdef\nab\nabcdef");
        b.set_cursor(5, false);
        b.move_down(false);
        assert_eq!(b.cursor(), 9); // end of short line
        b.move_down(false);
        assert_eq!(b.line_col(b.cursor()), (2, 5));
        b.move_up(false);
        b.move_up(false);
        assert_eq!(b.cursor(), 5);
        b.move_lines(-5, false);
        assert_eq!(b.cursor(), 5);
        b.move_lines(50, false);
        assert_eq!(b.line_col(b.cursor()).0, 2);
        b.move_home(false);
        assert_eq!(b.cursor(), 10);
        b.move_end(false);
        assert_eq!(b.cursor(), 16);
    }

    #[test]
    fn selection_replace_and_delete() {
        let mut b = Buffer::new("hello world");
        b.move_word_right(true);
        assert_eq!(b.selected_text().as_deref(), Some("hello"));
        b.insert_str("bye");
        assert_eq!(b.text(), "bye world");
        b.select_all();
        b.backspace();
        assert_eq!(b.text(), "");
        assert!(b.selection().is_none());
    }

    #[test]
    fn selection_collapse() {
        let mut b = Buffer::new("abcdef");
        b.set_cursor(2, false);
        b.move_right(true);
        b.move_right(true);
        assert_eq!(b.selection(), Some((2, 4)));
        b.move_left(false);
        assert_eq!((b.cursor(), b.selection()), (2, None));
    }

    #[test]
    fn undo_redo_coalesce() {
        let mut b = typed("hello");
        assert_eq!(b.undo.len(), 1);
        b.insert_char(' ');
        b.insert_char('x');
        b.backspace();
        assert_eq!(b.text(), "hello ");
        assert!(b.undo());
        assert_eq!(b.text(), "hello x");
        assert!(b.undo());
        assert_eq!(b.text(), "hello ");
        assert!(b.undo());
        assert_eq!(b.text(), "hello");
        assert!(b.undo());
        assert_eq!(b.text(), "");
        assert!(!b.undo());
        assert!(b.redo());
        assert_eq!(b.text(), "hello");
        assert_eq!(b.cursor(), 5);
        assert!(b.redo() && b.redo() && b.redo());
        assert_eq!(b.text(), "hello ");
        assert!(!b.redo());
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut b = typed("ab");
        b.undo();
        assert!(b.can_redo());
        b.insert_char('z');
        assert!(!b.can_redo());
    }

    #[test]
    fn undo_restores_selection_replace() {
        let mut b = Buffer::new("hello world");
        b.move_word_right(true);
        b.insert_str("X");
        b.undo();
        assert_eq!(b.text(), "hello world");
        assert_eq!(b.cursor(), 5);
    }

    #[test]
    fn modified_tracking() {
        let mut b = Buffer::new("a");
        assert!(!b.is_modified());
        b.set_cursor(1, false);
        b.insert_char('b');
        assert!(b.is_modified());
        b.mark_saved();
        assert!(!b.is_modified());
        b.insert_char('c'); // must not coalesce into the saved edit
        assert!(b.is_modified());
        b.undo();
        assert!(!b.is_modified());
        b.undo();
        assert!(b.is_modified());
    }

    #[test]
    fn undo_cap() {
        let mut b = Buffer::new("");
        for _ in 0..(MAX_UNDO + 20) {
            b.insert_char(' ');
        }
        assert_eq!(b.undo.len(), MAX_UNDO);
        assert!(b.is_modified());
    }
}
