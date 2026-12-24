//! Screen model driven by the vte parser.

use std::collections::VecDeque;
use vte::{Params, Perform};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attr {
    pub bold: bool,
    pub inverse: bool,
    pub underline: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub attr: Attr,
}

impl Default for Cell {
    fn default() -> Self {
        Cell {
            ch: ' ',
            attr: Attr::default(),
        }
    }
}

/// A rectangle of cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub row: u16,
    pub col: u16,
    pub rows: u16,
    pub cols: u16,
}

impl Rect {
    /// Pixel rectangle (x, y, w, h) for a given cell size.
    pub fn to_pixels(&self, cell_w: u32, cell_h: u32) -> (u32, u32, u32, u32) {
        (
            self.col as u32 * cell_w,
            self.row as u32 * cell_h,
            self.cols as u32 * cell_w,
            self.rows as u32 * cell_h,
        )
    }
}

/// What changed since the last `take_damage`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Damage {
    /// A full (flashing, ghost-clearing) refresh is wanted; `rects` is then the whole screen.
    pub full: bool,
    /// Changed areas for partial refresh (runs of consecutive dirty rows, bounding columns).
    pub rects: Vec<Rect>,
}

impl Damage {
    pub fn is_empty(&self) -> bool {
        !self.full && self.rects.is_empty()
    }
}

type Line = Vec<Cell>;

#[derive(Clone, Copy, Default)]
struct Saved {
    row: usize,
    col: usize,
    attr: Attr,
    origin: bool,
    pending_wrap: bool,
}

pub struct Screen {
    cols: usize,
    rows: usize,
    lines: Vec<Line>,
    /// The inactive buffer (alt when on main, main when on alt).
    other: Vec<Line>,
    alt: bool,
    row: usize,
    col: usize,
    pending_wrap: bool,
    attr: Attr,
    top: usize,
    bottom: usize,
    saved: Saved,
    saved_main: Saved,
    tabs: Vec<bool>,
    // modes
    autowrap: bool,
    origin: bool,
    insert: bool,
    lnm: bool,
    cursor_visible: bool,
    app_cursor: bool,
    app_keypad: bool,
    bracketed_paste: bool,
    // charsets
    g0_gfx: bool,
    g1_gfx: bool,
    shifted: bool,
    last_char: Option<char>,
    scrollback: VecDeque<Line>,
    scrollback_limit: usize,
    title: String,
    bell: bool,
    responses: Vec<u8>,
    // damage
    dirty: Vec<Option<(usize, usize)>>,
    full: bool,
    last_cursor: Option<(usize, usize)>,
}

impl Screen {
    pub fn new(cols: u16, rows: u16, scrollback_limit: usize) -> Screen {
        let cols = cols.max(1) as usize;
        let rows = rows.max(1) as usize;
        let mut s = Screen {
            cols,
            rows,
            lines: blank_grid(cols, rows),
            other: blank_grid(cols, rows),
            alt: false,
            row: 0,
            col: 0,
            pending_wrap: false,
            attr: Attr::default(),
            top: 0,
            bottom: rows - 1,
            saved: Saved::default(),
            saved_main: Saved::default(),
            tabs: default_tabs(cols),
            autowrap: true,
            origin: false,
            insert: false,
            lnm: false,
            cursor_visible: true,
            app_cursor: false,
            app_keypad: false,
            bracketed_paste: false,
            g0_gfx: false,
            g1_gfx: false,
            shifted: false,
            last_char: None,
            scrollback: VecDeque::new(),
            scrollback_limit,
            title: String::new(),
            bell: false,
            responses: Vec::new(),
            dirty: vec![None; rows],
            full: true,
            last_cursor: None,
        };
        s.mark_all();
        s
    }

    // ---- accessors ----
    pub fn cols(&self) -> u16 {
        self.cols as u16
    }
    pub fn rows(&self) -> u16 {
        self.rows as u16
    }
    pub fn cell(&self, row: u16, col: u16) -> Cell {
        self.lines
            .get(row as usize)
            .and_then(|l| l.get(col as usize))
            .copied()
            .unwrap_or_default()
    }
    pub fn row_cells(&self, row: u16) -> &[Cell] {
        &self.lines[row as usize]
    }
    /// Row text with trailing blanks removed.
    pub fn row_text(&self, row: u16) -> String {
        let s: String = self.lines[row as usize].iter().map(|c| c.ch).collect();
        s.trim_end().to_string()
    }
    /// (row, col), 0-based.
    pub fn cursor(&self) -> (u16, u16) {
        (self.row as u16, self.col as u16)
    }
    pub fn cursor_visible(&self) -> bool {
        self.cursor_visible
    }
    pub fn app_cursor(&self) -> bool {
        self.app_cursor
    }
    pub fn app_keypad(&self) -> bool {
        self.app_keypad
    }
    pub fn bracketed_paste(&self) -> bool {
        self.bracketed_paste
    }
    pub fn in_alt_screen(&self) -> bool {
        self.alt
    }
    pub fn scroll_region(&self) -> (u16, u16) {
        (self.top as u16, self.bottom as u16)
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn scrollback_len(&self) -> usize {
        self.scrollback.len()
    }
    /// Scrollback line, 0 = oldest.
    pub fn scrollback_row(&self, i: usize) -> Option<&[Cell]> {
        self.scrollback.get(i).map(|l| l.as_slice())
    }
    pub fn set_scrollback_limit(&mut self, limit: usize) {
        self.scrollback_limit = limit;
        while self.scrollback.len() > limit {
            self.scrollback.pop_front();
        }
    }
    /// True once if BEL was received.
    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.bell)
    }
    /// Bytes the terminal wants to send to the child (status reports).
    pub fn take_responses(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.responses)
    }

    // ---- damage ----
    pub fn request_full_refresh(&mut self) {
        self.full = true;
        self.mark_all();
    }

    /// Collect and clear the damage. Includes the old and new cursor cells.
    pub fn take_damage(&mut self) -> Damage {
        let cur = (self.row, self.col);
        if self.last_cursor != Some(cur) {
            if let Some((r, c)) = self.last_cursor {
                self.mark(r, c, c + 1);
            }
            self.mark(cur.0, cur.1, cur.1 + 1);
            self.last_cursor = Some(cur);
        }
        let full = std::mem::take(&mut self.full);
        let mut rects = Vec::new();
        if full {
            rects.push(Rect {
                row: 0,
                col: 0,
                rows: self.rows as u16,
                cols: self.cols as u16,
            });
            self.dirty.iter_mut().for_each(|d| *d = None);
            return Damage { full, rects };
        }
        let mut r = 0;
        while r < self.rows {
            if self.dirty[r].is_none() {
                r += 1;
                continue;
            }
            let start = r;
            let (mut c0, mut c1) = (usize::MAX, 0);
            while r < self.rows {
                match self.dirty[r].take() {
                    Some((a, b)) => {
                        c0 = c0.min(a);
                        c1 = c1.max(b);
                        r += 1;
                    }
                    None => break,
                }
            }
            rects.push(Rect {
                row: start as u16,
                col: c0 as u16,
                rows: (r - start) as u16,
                cols: (c1 - c0) as u16,
            });
        }
        Damage { full, rects }
    }

    fn mark(&mut self, row: usize, c0: usize, c1: usize) {
        if row >= self.rows {
            return;
        }
        let c1 = c1.min(self.cols);
        if c0 >= c1 {
            return;
        }
        self.dirty[row] = Some(match self.dirty[row] {
            Some((a, b)) => (a.min(c0), b.max(c1)),
            None => (c0, c1),
        });
    }
    fn mark_rows(&mut self, r0: usize, r1: usize) {
        for r in r0..=r1.min(self.rows - 1) {
            self.mark(r, 0, self.cols);
        }
    }
    fn mark_all(&mut self) {
        self.mark_rows(0, self.rows - 1);
    }

    // ---- resize ----
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let cols = cols.max(1) as usize;
        let rows = rows.max(1) as usize;
        if cols == self.cols && rows == self.rows {
            return;
        }
        // Active buffer: if shrinking, push top lines out so the cursor stays visible.
        while self.lines.len() > rows && self.row >= rows {
            let l = self.lines.remove(0);
            if !self.alt {
                self.push_scrollback(l);
            }
            self.row -= 1;
        }
        for g in [&mut self.lines, &mut self.other] {
            g.truncate(rows);
            while g.len() < rows {
                g.push(vec![Cell::default(); cols]);
            }
            for l in g.iter_mut() {
                l.resize(cols, Cell::default());
            }
        }
        for l in self.scrollback.iter_mut() {
            l.truncate(cols);
        }
        self.cols = cols;
        self.rows = rows;
        self.top = 0;
        self.bottom = rows - 1;
        self.row = self.row.min(rows - 1);
        self.col = self.col.min(cols - 1);
        self.pending_wrap = false;
        self.tabs = default_tabs(cols);
        self.dirty = vec![None; rows];
        self.last_cursor = None;
        self.full = true;
        self.mark_all();
    }

    // ---- primitives ----
    fn push_scrollback(&mut self, l: Line) {
        if self.scrollback_limit == 0 {
            return;
        }
        if self.scrollback.len() >= self.scrollback_limit {
            self.scrollback.pop_front();
        }
        self.scrollback.push_back(l);
    }

    fn blank_line(&self) -> Line {
        vec![Cell::default(); self.cols]
    }

    fn scroll_up(&mut self, n: usize) {
        let n = n.min(self.bottom - self.top + 1);
        for _ in 0..n {
            let l = self.lines.remove(self.top);
            if !self.alt && self.top == 0 {
                self.push_scrollback(l);
            }
            let b = self.blank_line();
            self.lines.insert(self.bottom, b);
        }
        self.mark_rows(self.top, self.bottom);
    }

    fn scroll_down(&mut self, n: usize) {
        let n = n.min(self.bottom - self.top + 1);
        for _ in 0..n {
            self.lines.remove(self.bottom);
            let b = self.blank_line();
            self.lines.insert(self.top, b);
        }
        self.mark_rows(self.top, self.bottom);
    }

    fn linefeed(&mut self) {
        if self.row == self.bottom {
            self.scroll_up(1);
        } else if self.row + 1 < self.rows {
            self.row += 1;
        }
    }

    fn reverse_index(&mut self) {
        if self.row == self.top {
            self.scroll_down(1);
        } else if self.row > 0 {
            self.row -= 1;
        }
    }

    fn goto(&mut self, row: usize, col: usize) {
        let (lo, hi) = if self.origin {
            (self.top, self.bottom)
        } else {
            (0, self.rows - 1)
        };
        let row = if self.origin { self.top + row } else { row };
        self.row = row.clamp(lo, hi);
        self.col = col.min(self.cols - 1);
        self.pending_wrap = false;
    }

    fn set_col(&mut self, col: usize) {
        self.col = col.min(self.cols - 1);
        self.pending_wrap = false;
    }

    fn put(&mut self, c: char) {
        let c = if (self.shifted && self.g1_gfx) || (!self.shifted && self.g0_gfx) {
            dec_graphics(c)
        } else {
            c
        };
        self.last_char = Some(c);
        if self.pending_wrap {
            if self.autowrap {
                self.col = 0;
                self.linefeed();
            }
            self.pending_wrap = false;
        }
        if self.insert {
            let l = &mut self.lines[self.row];
            l.pop();
            l.insert(self.col, Cell::default());
            self.mark(self.row, self.col, self.cols);
        }
        self.lines[self.row][self.col] = Cell {
            ch: c,
            attr: self.attr,
        };
        self.mark(self.row, self.col, self.col + 1);
        if self.col + 1 < self.cols {
            self.col += 1;
        } else {
            self.pending_wrap = true;
        }
    }

    fn erase_cells(&mut self, row: usize, c0: usize, c1: usize) {
        let c1 = c1.min(self.cols);
        self.lines[row][c0..c1].fill(Cell::default());
        self.mark(row, c0, c1);
    }

    fn erase_display(&mut self, mode: usize) {
        match mode {
            0 => {
                self.erase_cells(self.row, self.col, self.cols);
                for r in self.row + 1..self.rows {
                    self.erase_cells(r, 0, self.cols);
                }
            }
            1 => {
                for r in 0..self.row {
                    self.erase_cells(r, 0, self.cols);
                }
                self.erase_cells(self.row, 0, self.col + 1);
            }
            2 => {
                for r in 0..self.rows {
                    self.erase_cells(r, 0, self.cols);
                }
                self.full = true;
            }
            3 => self.scrollback.clear(),
            _ => {}
        }
    }

    fn erase_line(&mut self, mode: usize) {
        match mode {
            0 => self.erase_cells(self.row, self.col, self.cols),
            1 => self.erase_cells(self.row, 0, self.col + 1),
            2 => self.erase_cells(self.row, 0, self.cols),
            _ => {}
        }
    }

    fn save_cursor(&mut self) -> Saved {
        Saved {
            row: self.row,
            col: self.col,
            attr: self.attr,
            origin: self.origin,
            pending_wrap: self.pending_wrap,
        }
    }
    fn restore_cursor(&mut self, s: Saved) {
        self.row = s.row.min(self.rows - 1);
        self.col = s.col.min(self.cols - 1);
        self.attr = s.attr;
        self.origin = s.origin;
        self.pending_wrap = s.pending_wrap;
    }

    fn set_alt(&mut self, on: bool, save: bool) {
        if on == self.alt {
            return;
        }
        if on {
            if save {
                self.saved_main = self.save_cursor();
            }
            std::mem::swap(&mut self.lines, &mut self.other);
            self.alt = true;
            self.lines = blank_grid(self.cols, self.rows);
        } else {
            std::mem::swap(&mut self.lines, &mut self.other);
            self.alt = false;
            if save {
                let s = self.saved_main;
                self.restore_cursor(s);
            }
        }
        self.top = 0;
        self.bottom = self.rows - 1;
        self.full = true;
        self.mark_all();
    }

    /// RIS.
    fn reset(&mut self) {
        let (c, r, lim) = (self.cols as u16, self.rows as u16, self.scrollback_limit);
        let sb = std::mem::take(&mut self.scrollback);
        let title = std::mem::take(&mut self.title);
        *self = Screen::new(c, r, lim);
        self.scrollback = sb;
        self.title = title;
    }

    fn soft_reset(&mut self) {
        self.attr = Attr::default();
        self.origin = false;
        self.autowrap = true;
        self.insert = false;
        self.cursor_visible = true;
        self.app_cursor = false;
        self.top = 0;
        self.bottom = self.rows - 1;
        self.g0_gfx = false;
        self.g1_gfx = false;
        self.shifted = false;
        self.saved = Saved::default();
    }

    fn set_mode(&mut self, private: bool, mode: u16, on: bool) {
        if private {
            match mode {
                1 => self.app_cursor = on,
                6 => {
                    self.origin = on;
                    self.goto(0, 0);
                }
                7 => self.autowrap = on,
                25 => self.cursor_visible = on,
                47 | 1047 => self.set_alt(on, false),
                1049 => self.set_alt(on, true),
                2004 => self.bracketed_paste = on,
                _ => {}
            }
        } else {
            match mode {
                4 => self.insert = on,
                20 => self.lnm = on,
                _ => {}
            }
        }
    }

    fn sgr(&mut self, params: &Params) {
        let mut v: Vec<u16> = Vec::new();
        for g in params.iter() {
            // Colon forms (38:5:n) carry their own subparameters: ignore them.
            if g.len() > 1 && (g[0] == 38 || g[0] == 48 || g[0] == 58) {
                continue;
            }
            v.push(g[0]);
        }
        if v.is_empty() {
            v.push(0);
        }
        let mut i = 0;
        while i < v.len() {
            match v[i] {
                0 => self.attr = Attr::default(),
                1 => self.attr.bold = true,
                4 => self.attr.underline = true,
                7 => self.attr.inverse = true,
                22 => self.attr.bold = false,
                24 => self.attr.underline = false,
                27 => self.attr.inverse = false,
                38 | 48 | 58 => {
                    // Colors are not rendered on e-ink; skip their arguments.
                    match v.get(i + 1) {
                        Some(5) => i += 2,
                        Some(2) => i += 4,
                        _ => {}
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}

fn blank_grid(cols: usize, rows: usize) -> Vec<Line> {
    vec![vec![Cell::default(); cols]; rows]
}

fn default_tabs(cols: usize) -> Vec<bool> {
    (0..cols).map(|c| c % 8 == 0 && c > 0).collect()
}

fn dec_graphics(c: char) -> char {
    match c {
        '`' => '\u{25c6}',
        'a' => '\u{2592}',
        'j' => '\u{2518}',
        'k' => '\u{2510}',
        'l' => '\u{250c}',
        'm' => '\u{2514}',
        'n' => '\u{253c}',
        'q' => '\u{2500}',
        't' => '\u{251c}',
        'u' => '\u{2524}',
        'v' => '\u{2534}',
        'w' => '\u{252c}',
        'x' => '\u{2502}',
        '~' => '\u{00b7}',
        _ => c,
    }
}

impl Perform for Screen {
    fn print(&mut self, c: char) {
        self.put(c);
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x07 => self.bell = true,
            0x08 => {
                if self.col > 0 {
                    self.col -= 1;
                }
                self.pending_wrap = false;
            }
            0x09 => {
                let mut c = self.col + 1;
                while c < self.cols - 1 && !self.tabs[c] {
                    c += 1;
                }
                self.set_col(c);
            }
            0x0a..=0x0c => {
                self.pending_wrap = false;
                self.linefeed();
                if self.lnm {
                    self.col = 0;
                }
            }
            0x0d => self.set_col(0),
            0x0e => self.shifted = true,
            0x0f => self.shifted = false,
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell: bool) {
        if let (Some(cmd), Some(text)) = (params.first(), params.get(1)) {
            if matches!(*cmd, b"0" | b"2") {
                self.title = String::from_utf8_lossy(text).into_owned();
            }
        }
    }

    fn esc_dispatch(&mut self, inter: &[u8], _ignore: bool, byte: u8) {
        match (inter.first(), byte) {
            (None, b'7') => self.saved = self.save_cursor(),
            (None, b'8') => {
                let s = self.saved;
                self.restore_cursor(s);
            }
            (None, b'D') => {
                self.pending_wrap = false;
                self.linefeed();
            }
            (None, b'E') => {
                self.pending_wrap = false;
                self.linefeed();
                self.col = 0;
            }
            (None, b'M') => {
                self.pending_wrap = false;
                self.reverse_index();
            }
            (None, b'H') => self.tabs[self.col] = true,
            (None, b'c') => self.reset(),
            (None, b'=') => self.app_keypad = true,
            (None, b'>') => self.app_keypad = false,
            (Some(b'('), b) => self.g0_gfx = b == b'0',
            (Some(b')'), b) => self.g1_gfx = b == b'0',
            (Some(b'#'), b'8') => {
                // DECALN
                for r in 0..self.rows {
                    self.lines[r].iter_mut().for_each(|c| {
                        *c = Cell {
                            ch: 'E',
                            attr: Attr::default(),
                        }
                    });
                }
                self.mark_all();
            }
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, inter: &[u8], _ignore: bool, action: char) {
        let private = inter.first() == Some(&b'?');
        if action == 'm' && inter.is_empty() {
            self.sgr(params);
            return;
        }
        let v: Vec<u16> = params.iter().map(|g| g[0]).collect();
        let p = |i: usize, def: usize| -> usize {
            match v.get(i) {
                Some(&n) if n > 0 => n as usize,
                _ => def,
            }
        };
        let raw = |i: usize| v.get(i).copied().unwrap_or(0) as usize;

        if private || matches!(action, 'h' | 'l') && !inter.is_empty() {
            if action == 'h' || action == 'l' {
                for &m in &v {
                    self.set_mode(private, m, action == 'h');
                }
            }
            return;
        }
        match (inter.first(), action) {
            (Some(b'!'), 'p') => self.soft_reset(),
            (Some(b'>'), 'c') => self.responses.extend_from_slice(b"\x1b[>0;0;0c"),
            (Some(_), _) => {}
            (None, 'A') | (None, 'k') => {
                let lo = if self.row >= self.top { self.top } else { 0 };
                self.row = self.row.saturating_sub(p(0, 1)).max(lo);
                self.pending_wrap = false;
            }
            (None, 'B') | (None, 'e') => {
                let hi = if self.row <= self.bottom {
                    self.bottom
                } else {
                    self.rows - 1
                };
                self.row = (self.row + p(0, 1)).min(hi);
                self.pending_wrap = false;
            }
            (None, 'C') | (None, 'a') => self.set_col(self.col + p(0, 1)),
            (None, 'D') => self.set_col(self.col.saturating_sub(p(0, 1))),
            (None, 'E') => {
                let hi = if self.row <= self.bottom {
                    self.bottom
                } else {
                    self.rows - 1
                };
                self.row = (self.row + p(0, 1)).min(hi);
                self.set_col(0);
            }
            (None, 'F') => {
                let lo = if self.row >= self.top { self.top } else { 0 };
                self.row = self.row.saturating_sub(p(0, 1)).max(lo);
                self.set_col(0);
            }
            (None, 'G') | (None, '`') => self.set_col(p(0, 1) - 1),
            (None, 'H') | (None, 'f') => self.goto(p(0, 1) - 1, p(1, 1) - 1),
            (None, 'd') => {
                let c = self.col;
                self.goto(p(0, 1) - 1, c);
            }
            (None, 'I') => {
                for _ in 0..p(0, 1) {
                    self.execute(0x09);
                }
            }
            (None, 'Z') => {
                for _ in 0..p(0, 1) {
                    let mut c = self.col.saturating_sub(1);
                    while c > 0 && !self.tabs[c] {
                        c -= 1;
                    }
                    self.set_col(c);
                }
            }
            (None, 'J') => self.erase_display(raw(0)),
            (None, 'K') => self.erase_line(raw(0)),
            (None, 'L') => {
                if self.row >= self.top && self.row <= self.bottom {
                    let n = p(0, 1).min(self.bottom - self.row + 1);
                    for _ in 0..n {
                        self.lines.remove(self.bottom);
                        let b = self.blank_line();
                        self.lines.insert(self.row, b);
                    }
                    self.mark_rows(self.row, self.bottom);
                    self.set_col(0);
                }
            }
            (None, 'M') => {
                if self.row >= self.top && self.row <= self.bottom {
                    let n = p(0, 1).min(self.bottom - self.row + 1);
                    for _ in 0..n {
                        self.lines.remove(self.row);
                        let b = self.blank_line();
                        self.lines.insert(self.bottom, b);
                    }
                    self.mark_rows(self.row, self.bottom);
                    self.set_col(0);
                }
            }
            (None, '@') => {
                let n = p(0, 1).min(self.cols - self.col);
                let l = &mut self.lines[self.row];
                for _ in 0..n {
                    l.pop();
                    l.insert(self.col, Cell::default());
                }
                self.mark(self.row, self.col, self.cols);
            }
            (None, 'P') => {
                let n = p(0, 1).min(self.cols - self.col);
                let l = &mut self.lines[self.row];
                for _ in 0..n {
                    l.remove(self.col);
                    l.push(Cell::default());
                }
                self.mark(self.row, self.col, self.cols);
            }
            (None, 'X') => self.erase_cells(self.row, self.col, self.col + p(0, 1)),
            (None, 'S') => self.scroll_up(p(0, 1)),
            (None, 'T') => self.scroll_down(p(0, 1)),
            (None, 'b') => {
                if let Some(c) = self.last_char {
                    for _ in 0..p(0, 1).min(self.rows * self.cols) {
                        self.put(c);
                    }
                }
            }
            (None, 'g') => match raw(0) {
                0 => self.tabs[self.col] = false,
                3 => self.tabs.iter_mut().for_each(|t| *t = false),
                _ => {}
            },
            (None, 'h') | (None, 'l') => {
                for &m in &v {
                    self.set_mode(false, m, action == 'h');
                }
            }
            (None, 'r') => {
                let top = p(0, 1) - 1;
                let bot = p(1, self.rows).min(self.rows) - 1;
                if top < bot {
                    self.top = top;
                    self.bottom = bot;
                    self.goto(0, 0);
                }
            }
            (None, 's') => self.saved = self.save_cursor(),
            (None, 'u') => {
                let s = self.saved;
                self.restore_cursor(s);
            }
            (None, 'n') => match raw(0) {
                5 => self.responses.extend_from_slice(b"\x1b[0n"),
                6 => {
                    let r = if self.origin {
                        self.row - self.top
                    } else {
                        self.row
                    } + 1;
                    self.responses
                        .extend_from_slice(format!("\x1b[{};{}R", r, self.col + 1).as_bytes());
                }
                _ => {}
            },
            (None, 'c') => self.responses.extend_from_slice(b"\x1b[?1;2c"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Terminal;

    fn term(cols: u16, rows: u16) -> Terminal {
        Terminal::new(cols, rows, 100)
    }
    fn t(rows: &[&str]) -> Vec<String> {
        rows.iter().map(|s| s.to_string()).collect()
    }
    fn screen_text(tm: &Terminal) -> Vec<String> {
        (0..tm.screen.rows())
            .map(|r| tm.screen.row_text(r))
            .collect()
    }

    #[test]
    fn print_and_newline() {
        let mut tm = term(10, 3);
        tm.feed(b"ab\r\ncd");
        assert_eq!(screen_text(&tm), t(&["ab", "cd", ""]));
        assert_eq!(tm.screen.cursor(), (1, 2));
    }

    #[test]
    fn cursor_moves() {
        let mut tm = term(10, 5);
        tm.feed(b"\x1b[3;4H");
        assert_eq!(tm.screen.cursor(), (2, 3));
        tm.feed(b"\x1b[A\x1b[2C");
        assert_eq!(tm.screen.cursor(), (1, 5));
        tm.feed(b"\x1b[2B\x1b[3D");
        assert_eq!(tm.screen.cursor(), (3, 2));
        tm.feed(b"\x1b[H");
        assert_eq!(tm.screen.cursor(), (0, 0));
        tm.feed(b"\x1b[99;99H");
        assert_eq!(tm.screen.cursor(), (4, 9));
        tm.feed(b"\x1b[2G\x1b[3d");
        assert_eq!(tm.screen.cursor(), (2, 1));
        tm.feed(b"\x1b7\x1b[H\x1b8");
        assert_eq!(tm.screen.cursor(), (2, 1));
    }

    #[test]
    fn wrap_is_deferred() {
        let mut tm = term(4, 3);
        tm.feed(b"abcd");
        assert_eq!(tm.screen.cursor(), (0, 3));
        tm.feed(b"e");
        assert_eq!(screen_text(&tm), t(&["abcd", "e", ""]));
        assert_eq!(tm.screen.cursor(), (1, 1));
    }

    #[test]
    fn no_autowrap() {
        let mut tm = term(4, 2);
        tm.feed(b"\x1b[?7labcdef");
        assert_eq!(screen_text(&tm), t(&["abcf", ""]));
    }

    #[test]
    fn erase() {
        let mut tm = term(5, 3);
        tm.feed(b"aaaaa\r\nbbbbb\r\nccccc\x1b[2;3H");
        tm.feed(b"\x1b[K");
        assert_eq!(screen_text(&tm), t(&["aaaaa", "bb", "ccccc"]));
        tm.feed(b"\x1b[1K");
        assert_eq!(screen_text(&tm), t(&["aaaaa", "", "ccccc"]));
        tm.feed(b"\x1b[3;3H\x1b[J");
        assert_eq!(screen_text(&tm), t(&["aaaaa", "", "cc"]));
        tm.feed(b"\x1b[1J");
        assert_eq!(screen_text(&tm), t(&["", "", ""]));
        tm.feed(b"x\x1b[2J");
        assert_eq!(screen_text(&tm), t(&["", "", ""]));
    }

    #[test]
    fn insert_delete_chars_lines() {
        let mut tm = term(6, 4);
        tm.feed(b"abcdef\x1b[1;3H\x1b[2@");
        assert_eq!(tm.screen.row_text(0), "ab  cd");
        tm.feed(b"\x1b[3P");
        assert_eq!(tm.screen.row_text(0), "abd");
        tm.feed(b"\x1b[2X");
        assert_eq!(tm.screen.row_text(0), "ab");
        tm.feed(b"\x1b[H\r\n1\r\n2\x1b[2;1H\x1b[L");
        assert_eq!(screen_text(&tm), t(&["ab", "", "1", "2"]));
        tm.feed(b"\x1b[2M");
        assert_eq!(screen_text(&tm), t(&["ab", "2", "", ""]));
    }

    #[test]
    fn scrolling_and_scrollback() {
        let mut tm = term(5, 3);
        tm.feed(b"1\r\n2\r\n3\r\n4");
        assert_eq!(screen_text(&tm), t(&["2", "3", "4"]));
        assert_eq!(tm.screen.scrollback_len(), 1);
        assert_eq!(tm.screen.scrollback_row(0).unwrap()[0].ch, '1');
    }

    #[test]
    fn scrollback_limit() {
        let mut tm = Terminal::new(5, 2, 3);
        for i in 0..10 {
            tm.feed(format!("{i}\r\n").as_bytes());
        }
        assert_eq!(tm.screen.scrollback_len(), 3);
        assert_eq!(tm.screen.scrollback_row(2).unwrap()[0].ch, '8');
    }

    #[test]
    fn scroll_region() {
        let mut tm = term(5, 5);
        tm.feed(b"a\r\nb\r\nc\r\nd\r\ne");
        tm.feed(b"\x1b[2;4r");
        assert_eq!(tm.screen.scroll_region(), (1, 3));
        assert_eq!(tm.screen.cursor(), (0, 0));
        tm.feed(b"\x1b[4;1H\n");
        assert_eq!(screen_text(&tm), t(&["a", "c", "d", "", "e"]));
        assert_eq!(tm.screen.scrollback_len(), 0);
        tm.feed(b"\x1b[2;1H\x1bM");
        assert_eq!(screen_text(&tm), t(&["a", "", "c", "d", "e"]));
        tm.feed(b"\x1b[S");
        assert_eq!(screen_text(&tm), t(&["a", "c", "d", "", "e"]));
        tm.feed(b"\x1b[T");
        assert_eq!(screen_text(&tm), t(&["a", "", "c", "d", "e"]));
        // Cursor up stops at the top margin.
        tm.feed(b"\x1b[3;1H\x1b[9A");
        assert_eq!(tm.screen.cursor(), (1, 0));
        tm.feed(b"\x1b[r");
        assert_eq!(tm.screen.scroll_region(), (0, 4));
    }

    #[test]
    fn origin_mode() {
        let mut tm = term(5, 5);
        tm.feed(b"\x1b[2;4r\x1b[?6h\x1b[1;1H");
        assert_eq!(tm.screen.cursor(), (1, 0));
        tm.feed(b"\x1b[99;1H");
        assert_eq!(tm.screen.cursor(), (3, 0));
        tm.feed(b"\x1b[6n");
        assert_eq!(tm.screen.take_responses(), b"\x1b[3;1R");
    }

    #[test]
    fn alt_screen() {
        let mut tm = term(5, 3);
        tm.feed(b"main\x1b[2;2H");
        tm.feed(b"\x1b[?1049h");
        assert!(tm.screen.in_alt_screen());
        assert_eq!(screen_text(&tm), t(&["", "", ""]));
        tm.feed(b"\x1b[Halt\r\n\r\n\r\n\r\nx");
        assert_eq!(
            tm.screen.scrollback_len(),
            0,
            "alt screen does not feed scrollback"
        );
        tm.screen.take_damage();
        tm.feed(b"\x1b[?1049l");
        assert!(!tm.screen.in_alt_screen());
        assert_eq!(screen_text(&tm), t(&["main", "", ""]));
        assert_eq!(tm.screen.cursor(), (1, 1));
        let d = tm.screen.take_damage();
        assert!(d.full, "switching screens requests a full refresh");
    }

    #[test]
    fn sgr() {
        let mut tm = term(10, 2);
        tm.feed(b"\x1b[1;4mA\x1b[7mB\x1b[22mC\x1b[0mD\x1b[38;5;1mE\x1b[38;2;1;2;3;7mF");
        let c = |i| tm.screen.cell(0, i);
        assert!(c(0).attr.bold && c(0).attr.underline && !c(0).attr.inverse);
        assert!(c(1).attr.bold && c(1).attr.inverse);
        assert!(!c(2).attr.bold && c(2).attr.inverse && c(2).attr.underline);
        assert_eq!(c(3).attr, Default::default());
        // Colour arguments must not be taken as attributes.
        assert_eq!(c(4).attr, Default::default());
        assert!(c(5).attr.inverse && !c(5).attr.bold);
        tm.feed(b"\x1b[m\x1b[1mG\x1b[mH");
        assert!(tm.screen.cell(0, 6).attr.bold);
        assert_eq!(tm.screen.cell(0, 7).attr, Default::default());
    }

    #[test]
    fn modes_and_queries() {
        let mut tm = term(10, 3);
        tm.feed(b"\x1b[?1h\x1b[?25l\x1b[?2004h");
        assert!(
            tm.screen.app_cursor() && !tm.screen.cursor_visible() && tm.screen.bracketed_paste()
        );
        tm.feed(b"\x1b[?1l\x1b[?25h\x1b[?2004l");
        assert!(
            !tm.screen.app_cursor() && tm.screen.cursor_visible() && !tm.screen.bracketed_paste()
        );
        tm.feed(b"\x1b[2;5H\x1b[6n\x1b[c\x1b[5n");
        assert_eq!(tm.screen.take_responses(), b"\x1b[2;5R\x1b[?1;2c\x1b[0n");
    }

    #[test]
    fn tabs_and_controls() {
        let mut tm = term(20, 2);
        tm.feed(b"a\tb\tc");
        assert_eq!(tm.screen.cell(0, 8).ch, 'b');
        assert_eq!(tm.screen.cell(0, 16).ch, 'c');
        tm.feed(b"\x08\x08X");
        assert_eq!(tm.screen.cell(0, 15).ch, 'X');
        tm.feed(b"\x1b[Z");
        assert_eq!(tm.screen.cursor().1, 8);
        tm.feed(b"\x07");
        assert!(tm.screen.take_bell());
        assert!(!tm.screen.take_bell());
    }

    #[test]
    fn utf8_osc_and_repeat() {
        let mut tm = term(10, 2);
        tm.feed("h\u{e9}llo".as_bytes());
        assert_eq!(tm.screen.row_text(0), "h\u{e9}llo");
        tm.feed(b"\x1b]0;my title\x07");
        assert_eq!(tm.screen.title(), "my title");
        tm.feed(b"\x1b]2;two\x1b\\");
        assert_eq!(tm.screen.title(), "two");
        tm.feed(b"\x1b[2J\x1b[Hx\x1b[3b");
        assert_eq!(tm.screen.row_text(0), "xxxx");
    }

    #[test]
    fn line_drawing() {
        let mut tm = term(5, 1);
        tm.feed(b"\x1b(0lqk\x1b(Bq");
        assert_eq!(tm.screen.row_text(0), "\u{250c}\u{2500}\u{2510}q");
    }

    #[test]
    fn resize_keeps_cursor_row_and_pushes_scrollback() {
        let mut tm = term(6, 4);
        tm.feed(b"1\r\n2\r\n3\r\n4");
        tm.screen.take_damage();
        tm.resize(4, 2);
        assert_eq!(tm.screen.rows(), 2);
        assert_eq!(screen_text(&tm), t(&["3", "4"]));
        assert_eq!(tm.screen.scrollback_len(), 2);
        assert_eq!(tm.screen.cursor(), (1, 1));
        assert!(tm.screen.take_damage().full);
        tm.resize(8, 5);
        assert_eq!((tm.screen.cols(), tm.screen.rows()), (8, 5));
        assert_eq!(tm.screen.scroll_region(), (0, 4));
        tm.feed(b"\x1b[5;8Hz");
        assert_eq!(tm.screen.cell(4, 7).ch, 'z');
    }

    #[test]
    fn damage_rects() {
        let mut tm = term(10, 6);
        assert!(tm.screen.take_damage().full);
        assert!(tm.screen.take_damage().is_empty());
        tm.feed(b"\x1b[2;3Hab");
        let d = tm.screen.take_damage();
        assert!(!d.full);
        // Old cursor cell (row 0) and the new text (row 1) form one run of rows.
        assert_eq!(
            d.rects,
            vec![super::Rect {
                row: 0,
                col: 0,
                rows: 2,
                cols: 5
            }]
        );
        tm.feed(b"\x1b[5;1Hx\x1b[6;1Hy");
        let d = tm.screen.take_damage();
        assert!(
            d.rects
                .iter()
                .any(|r| r.row == 4 && r.rows == 2 && r.col == 0 && r.cols >= 1),
            "{d:?}"
        );
        tm.screen.request_full_refresh();
        let d = tm.screen.take_damage();
        assert!(d.full && d.rects.len() == 1 && d.rects[0].rows == 6);
        assert_eq!(
            super::Rect {
                row: 1,
                col: 2,
                rows: 3,
                cols: 4
            }
            .to_pixels(10, 20),
            (20, 20, 40, 60)
        );
    }

    #[test]
    fn scroll_dirties_region_and_cursor_cells() {
        let mut tm = term(5, 4);
        tm.screen.take_damage();
        tm.feed(b"\x1b[4;1H\n");
        let d = tm.screen.take_damage();
        assert!(d.rects.iter().map(|r| r.rows).sum::<u16>() >= 4);
    }

    #[test]
    fn ris_resets() {
        let mut tm = term(5, 3);
        tm.feed(b"abc\x1b[1m\x1b[?1h\x1bc");
        assert_eq!(screen_text(&tm), t(&["", "", ""]));
        assert!(!tm.screen.app_cursor());
        tm.feed(b"x");
        assert_eq!(tm.screen.cell(0, 0).attr, Default::default());
    }

    #[test]
    fn vi_like_session() {
        // Typical full-screen app: alt screen, clear, draw status, restore.
        let mut tm = term(20, 5);
        tm.feed(b"$ vi\r\n\x1b[?1049h\x1b[?1h\x1b=\x1b[H\x1b[2J~\r\n~\x1b[5;1H\x1b[7mfile\x1b[m\x1b[1;1H");
        assert_eq!(tm.screen.row_text(0), "~");
        assert!(tm.screen.cell(4, 0).attr.inverse);
        assert!(tm.screen.app_cursor() && tm.screen.app_keypad());
        tm.feed(b"\x1b[?1049l\x1b[?1l\x1b>");
        assert_eq!(tm.screen.row_text(0), "$ vi");
    }
}
