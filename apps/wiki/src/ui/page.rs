//! An article set in type and cut into screen pages (no scrolling on e-ink). Unlike a plain
//! reader page, the words of a paragraph differ: some are bold, some are links that can be
//! tapped, some are formulas. So lines are broken here, word by word, and a page is a list of
//! things to draw at fixed places, with the places of its links beside it.
//!
//! Long articles take a while to set on the device, so the work is done a block at a time
//! ([`Layouter::step`]): the page asked for is shown as soon as it is ready and the rest
//! (and with it the page count) follows in the background.

use std::collections::HashMap;
use std::rc::Rc;

use rosie_app::rosie_ui::text::Text;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::Rect;

use crate::doc::{Block, Cell, Doc, Inline, Style, Table};
use crate::store::TextSize;

/// The type an article is set in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typo {
    pub size: TextSize,
    pub serif: bool,
}

/// Left indent of quotes (a bar is drawn in it) and of each level of a list.
const INDENT: i32 = 28;
/// Space left and right of the text in a table cell, and above and below it.
const CELL_X: i32 = 8;
const CELL_Y: i32 = 6;
/// Narrowest column a table is drawn with; a table that needs narrower ones is listed instead.
const MIN_COL: u32 = 84;

/// What a block is set as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Title,
    Heading(u8),
    Para,
    Item,
    Quote,
    Note,
    Pre,
    Rule,
    Figure,
    Table,
}

impl Typo {
    fn body_pt(&self) -> f32 {
        match self.size {
            TextSize::Small => 10.5,
            TextSize::Medium => 12.0,
            TextSize::Large => 14.0,
            TextSize::Huge => 16.5,
        }
    }

    fn family(&self) -> Family {
        if self.serif {
            Family::Serif
        } else {
            Family::Sans
        }
    }

    pub fn style(&self, kind: Kind) -> TextStyle {
        let (family, pt) = (self.family(), self.body_pt());
        let lh = if self.serif { 1.42 } else { 1.38 };
        match kind {
            Kind::Title => TextStyle::new(Family::Serif, pt + 6.0, 600, 1.18),
            Kind::Heading(2) => TextStyle::new(family, pt + 3.0, 700, 1.22),
            Kind::Heading(3) => TextStyle::new(family, pt + 1.5, 700, 1.25),
            Kind::Heading(_) => TextStyle::new(family, pt, 700, 1.3),
            Kind::Quote => TextStyle::new(family, pt, 400, lh).color(INK_2),
            Kind::Note | Kind::Figure => {
                TextStyle::new(family, (pt - 2.0).max(9.0), 400, 1.32).color(INK_2)
            }
            Kind::Pre => TextStyle::new(Family::Mono, (pt - 2.5).max(8.5), 400, 1.3),
            Kind::Table => TextStyle::new(Family::Sans, (pt - 2.0).max(9.0), 400, 1.28),
            Kind::Para | Kind::Item | Kind::Rule => TextStyle::new(family, pt, 400, lh),
        }
    }

    /// Height of one body line, in px.
    pub fn body_line(&self) -> u32 {
        line_h(&self.style(Kind::Para))
    }

    /// Space between a block and the one before it on the page.
    fn gap(&self, before: Kind, kind: Kind) -> u32 {
        let para = (self.body_line() as f32 * 0.55).round() as u32;
        match (before, kind) {
            (Kind::Title, _) => para + 6,
            (Kind::Item, Kind::Item) => para / 2,
            (_, Kind::Heading(2)) => para * 2,
            (_, Kind::Heading(_)) => para + para / 2,
            (Kind::Heading(_), _) => para / 2 + 2,
            (_, Kind::Table | Kind::Figure) | (Kind::Table | Kind::Figure, _) => para + 6,
            _ => para,
        }
    }
}

fn line_h(s: &TextStyle) -> u32 {
    (s.px() * s.line_height).ceil() as u32
}

/// The style of a run of text inside a block set in `base`.
fn run_style(base: TextStyle, s: Style) -> TextStyle {
    let mut t = base;
    if s.mono {
        t.family = Family::Mono;
        t.size_pt = base.size_pt * 0.9;
    }
    if s.bold {
        t.weight = 700;
    }
    // Only the serif has an italic cut; in the sans the words stay upright.
    if s.italic && t.family == Family::Serif && t.weight < 600 {
        t.italic = true;
    }
    if s.shift != 0 {
        t.size_pt *= 0.72;
    }
    t
}

/// One thing drawn on a page.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// One line of text in one style, from (x, y) on, `w` wide.
    Text {
        x: i32,
        y: i32,
        w: u32,
        text: String,
        style: TextStyle,
    },
    Fill {
        r: Rect,
        grey: u8,
    },
    Image {
        r: Rect,
        src: String,
        formula: bool,
    },
}

impl Op {
    fn shift(&mut self, dx: i32, dy: i32) {
        match self {
            Op::Text { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Op::Fill { r, .. } | Op::Image { r, .. } => {
                r.x += dx;
                r.y += dy;
            }
        }
    }
}

/// A set line (or a table row, or a picture): what cannot be cut by a page end.
#[derive(Clone, Debug, Default)]
struct Row {
    h: u32,
    /// Space above it when it is not the first on its page.
    gap: u32,
    ops: Vec<Op>,
    links: Vec<(Rect, u32)>,
    /// The page must not end after this row (a heading, the first line of a paragraph).
    keep: bool,
    block: usize,
    /// The first row of its block.
    first: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub ops: Vec<Op>,
    /// Where a tap follows a link: the place of its words and its number in the document.
    pub links: Vec<(Rect, u32)>,
    /// The block the page begins with (or goes on with).
    pub block: usize,
}

/// A set line of inline text, relative to its own top left corner.
struct Line {
    h: u32,
    ops: Vec<Op>,
    links: Vec<(Rect, u32)>,
}

enum Atom {
    Word {
        text: String,
        st: Style,
        link: Option<u32>,
        glue: bool,
        w: u32,
    },
    Img {
        src: String,
        w: u32,
        h: u32,
        formula: bool,
        glue: bool,
    },
    Break,
}

impl Atom {
    fn glue(&self) -> bool {
        match self {
            Atom::Word { glue, .. } | Atom::Img { glue, .. } => *glue,
            Atom::Break => false,
        }
    }
    fn width(&self) -> u32 {
        match self {
            Atom::Word { w, .. } | Atom::Img { w, .. } => *w,
            Atom::Break => 0,
        }
    }
}

fn style_key(s: &TextStyle) -> u64 {
    (s.family as u64)
        | ((s.size_pt * 16.0) as u64) << 8
        | (s.weight as u64) << 32
        | (s.italic as u64) << 48
}

/// Widths of words already measured: an article says "the" a thousand times.
#[derive(Default)]
pub struct Widths {
    words: HashMap<u64, HashMap<String, u32>>,
    spaces: HashMap<u64, u32>,
}

impl Widths {
    fn word(&mut self, text: &mut Text, s: &str, style: &TextStyle) -> u32 {
        let map = self.words.entry(style_key(style)).or_default();
        if let Some(w) = map.get(s) {
            return *w;
        }
        let w = text.width(s, style);
        // (Not without bound: a huge page of unique words must not eat the memory.)
        if map.len() < 60_000 {
            map.insert(s.to_string(), w);
        }
        w
    }

    fn space(&mut self, text: &mut Text, style: &TextStyle) -> u32 {
        *self.spaces.entry(style_key(style)).or_insert_with(|| {
            let (with, without) = (
                text.width("n n n n n n n n n", style),
                text.width("nnnnnnnnn", style),
            );
            ((with.saturating_sub(without)) as f32 / 8.0)
                .round()
                .max(2.0) as u32
        })
    }
}

/// Everything a block is set with.
struct Setter<'a> {
    text: &'a mut Text,
    widths: &'a mut Widths,
    typo: Typo,
    /// Height of a page: nothing is set taller.
    page_h: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Al {
    Left,
    Center,
}

impl Setter<'_> {
    fn atoms(&mut self, inl: &[Inline], base: &TextStyle, width: u32) -> Vec<Atom> {
        let mut out = Vec::new();
        // Whether white space lies between the last atom and the next.
        let mut spaced = true;
        for i in inl {
            match i {
                Inline::Break => {
                    out.push(Atom::Break);
                    spaced = true;
                }
                Inline::Image { src, w, h, formula } => {
                    let (mut w, mut h) = (*w as f32, *h as f32);
                    if *formula {
                        // Hundredths of an ex; the x-height is about half the type size.
                        let ex = base.px() * 0.5 / 100.0;
                        (w, h) = (w * ex, h * ex);
                    }
                    let fit = (width as f32 / w)
                        .min(self.page_h as f32 * 0.5 / h)
                        .min(1.0);
                    out.push(Atom::Img {
                        src: src.clone(),
                        w: (w * fit).round().max(1.0) as u32,
                        h: (h * fit).round().max(1.0) as u32,
                        formula: *formula,
                        glue: !spaced,
                    });
                    spaced = false;
                }
                Inline::Text { text, style, link } => {
                    let st = run_style(*base, *style);
                    let mut first = true;
                    for word in text.split(' ') {
                        if word.is_empty() {
                            spaced = true;
                            first = false;
                            continue;
                        }
                        if !first {
                            spaced = true;
                        }
                        first = false;
                        let w = self.widths.word(self.text, word, &st);
                        if w <= width {
                            out.push(Atom::Word {
                                text: word.to_string(),
                                st: *style,
                                link: *link,
                                glue: !spaced,
                                w,
                            });
                        } else {
                            // One endless word (an address): cut it where the line ends.
                            let mut rest = word;
                            let mut glue = !spaced;
                            while !rest.is_empty() {
                                let mut end = rest.len();
                                let mut pw = self.widths.word(self.text, rest, &st);
                                while pw > width && end > 1 {
                                    // Shorten in proportion, then by a character at a time.
                                    let guess = ((end as u64 * width as u64 / pw.max(1) as u64)
                                        as usize)
                                        .clamp(1, end - 1);
                                    end = guess;
                                    while !rest.is_char_boundary(end) {
                                        end -= 1;
                                    }
                                    if end == 0 {
                                        end = rest.chars().next().map_or(1, char::len_utf8);
                                        pw = self.text.width(&rest[..end], &st);
                                        break;
                                    }
                                    pw = self.text.width(&rest[..end], &st);
                                }
                                out.push(Atom::Word {
                                    text: rest[..end].to_string(),
                                    st: *style,
                                    link: *link,
                                    glue,
                                    w: pw.min(width),
                                });
                                rest = &rest[end..];
                                glue = false;
                            }
                        }
                        spaced = false;
                    }
                    if text.ends_with(' ') {
                        spaced = true;
                    }
                }
            }
        }
        out
    }

    /// Break inline text into lines `width` wide.
    fn flow(&mut self, inl: &[Inline], base: &TextStyle, width: u32, align: Al) -> Vec<Line> {
        let width = width.max(40);
        let atoms = self.atoms(inl, base, width);
        let space = self.widths.space(self.text, base);
        let mut lines = Vec::new();
        let mut start = 0;
        while start < atoms.len() {
            if matches!(atoms[start], Atom::Break) {
                start += 1;
                continue;
            }
            // Take atoms while they fit; a break is only made where white space was.
            let (mut end, mut x) = (start, 0u32);
            let mut last_gap = None;
            while end < atoms.len() && !matches!(atoms[end], Atom::Break) {
                let a = &atoms[end];
                let sp = if end == start || a.glue() { 0 } else { space };
                if end > start && x + sp + a.width() > width {
                    break;
                }
                if end > start && !a.glue() {
                    last_gap = Some(end);
                }
                x += sp + a.width();
                end += 1;
            }
            let full = end < atoms.len() && !matches!(atoms[end], Atom::Break);
            if full && atoms[end].glue() {
                // The line ended inside a group of glued atoms ("word" + ","): the whole
                // group moves on, unless it is the line.
                if let Some(g) = last_gap {
                    end = g;
                }
            }
            lines.push(self.line(&atoms[start..end], base, space, width, align));
            start = end;
        }
        lines
    }

    /// Place the atoms of one line. Words that follow each other in one style are drawn as
    /// one piece of text, so their spacing is the font's own.
    fn line(
        &mut self,
        atoms: &[Atom],
        base: &TextStyle,
        space: u32,
        width: u32,
        align: Al,
    ) -> Line {
        let base_h = line_h(base);
        let tallest = atoms
            .iter()
            .map(|a| {
                if let Atom::Img { h, .. } = a {
                    *h + 4
                } else {
                    0
                }
            })
            .max()
            .unwrap_or(0);
        let h = base_h.max(tallest);
        let top = ((h - base_h) / 2) as i32;
        let (mut ops, mut links) = (Vec::new(), Vec::new());
        let mut x = 0i32;
        let mut i = 0;
        while i < atoms.len() {
            if i > 0 && !atoms[i].glue() {
                x += space as i32;
            }
            match &atoms[i] {
                Atom::Break => i += 1,
                Atom::Img {
                    src,
                    w,
                    h: ih,
                    formula,
                    ..
                } => {
                    ops.push(Op::Image {
                        r: Rect::new(x, (h as i32 - *ih as i32) / 2, *w, *ih),
                        src: src.clone(),
                        formula: *formula,
                    });
                    x += *w as i32;
                    i += 1;
                }
                Atom::Word { text, st, link, .. } => {
                    let mut run = text.clone();
                    let mut j = i + 1;
                    while let Some(Atom::Word {
                        text: t,
                        st: s2,
                        link: l2,
                        glue,
                        ..
                    }) = atoms.get(j)
                    {
                        if s2 != st || l2 != link {
                            break;
                        }
                        if !*glue {
                            run.push(' ');
                        }
                        run.push_str(t);
                        j += 1;
                    }
                    let style = run_style(*base, *st);
                    let w = if j == i + 1 {
                        atoms[i].width()
                    } else {
                        self.text.width(&run, &style)
                    };
                    let rh = line_h(&style);
                    let y = top
                        + if st.shift < 0 {
                            base_h as i32 - rh as i32
                        } else {
                            0
                        };
                    if let Some(l) = link {
                        // A quiet line under the words: enough to find a link, not enough
                        // to make a page of them hard to read.
                        let under = top + (base_h as f32 * 0.5 + base.px() * 0.42).round() as i32;
                        ops.push(Op::Fill {
                            r: Rect::new(x, under, w, 1),
                            grey: INK_3,
                        });
                        links.push((Rect::new(x, 0, w, h), *l));
                    }
                    ops.push(Op::Text {
                        x,
                        y,
                        w,
                        text: run,
                        style,
                    });
                    x += w as i32;
                    i = j;
                }
            }
        }
        let w = x.max(0) as u32;
        if align == Al::Center && w < width {
            let dx = ((width - w) / 2) as i32;
            ops.iter_mut().for_each(|o| o.shift(dx, 0));
            links.iter_mut().for_each(|(r, _)| r.x += dx);
        }
        Line { h, ops, links }
    }

    /// The width inline text takes on one line (capped: nobody needs to know beyond).
    fn natural(&mut self, inl: &[Inline], base: &TextStyle, cap: u32) -> u32 {
        let space = self.widths.space(self.text, base);
        let (mut best, mut x) = (0u32, 0u32);
        for (i, a) in self.atoms(inl, base, cap).iter().enumerate() {
            match a {
                Atom::Break => {
                    best = best.max(x);
                    x = 0;
                }
                a => {
                    x += a.width()
                        + if i == 0 || a.glue() || x == 0 {
                            0
                        } else {
                            space
                        }
                }
            }
            if x >= cap {
                return cap;
            }
        }
        best.max(x)
    }

    /// The widest single word (a column is not made narrower than its longest word, within reason).
    fn widest_word(&mut self, inl: &[Inline], base: &TextStyle, cap: u32) -> u32 {
        self.atoms(inl, base, cap)
            .iter()
            .map(Atom::width)
            .max()
            .unwrap_or(0)
            .min(cap)
    }

    fn rows_of(lines: Vec<Line>, x: i32, block: usize) -> Vec<Row> {
        let n = lines.len();
        lines
            .into_iter()
            .enumerate()
            .map(|(i, mut l)| {
                l.ops.iter_mut().for_each(|o| o.shift(x, 0));
                l.links.iter_mut().for_each(|(r, _)| r.x += x);
                // No single line of a paragraph alone at the foot or the head of a page.
                let keep = n >= 2 && (i == 0 || (n >= 3 && i == n - 2));
                Row {
                    h: l.h,
                    gap: 0,
                    ops: l.ops,
                    links: l.links,
                    keep,
                    block,
                    first: i == 0,
                }
            })
            .collect()
    }

    /// The rows of one block, `width` wide. The first row's `gap` is set by the caller.
    fn block(&mut self, b: &Block, index: usize, width: u32) -> (Kind, Vec<Row>) {
        match b {
            Block::Heading { level, text } => {
                let kind = if *level == 1 {
                    Kind::Title
                } else {
                    Kind::Heading(*level)
                };
                let lines = self.flow(text, &self.typo.style(kind), width, Al::Left);
                let mut rows = Self::rows_of(lines, 0, index);
                rows.iter_mut().for_each(|r| r.keep = true);
                (kind, rows)
            }
            Block::Para(t) => (
                Kind::Para,
                Self::rows_of(
                    self.flow(t, &self.typo.style(Kind::Para), width, Al::Left),
                    0,
                    index,
                ),
            ),
            Block::Note(t) => (
                Kind::Note,
                Self::rows_of(
                    self.flow(t, &self.typo.style(Kind::Note), width, Al::Left),
                    0,
                    index,
                ),
            ),
            Block::Quote(t) => {
                let lines = self.flow(
                    t,
                    &self.typo.style(Kind::Quote),
                    width.saturating_sub(INDENT as u32),
                    Al::Left,
                );
                let mut rows = Self::rows_of(lines, INDENT, index);
                for r in &mut rows {
                    r.ops.push(Op::Fill {
                        r: Rect::new(6, 0, 4, r.h),
                        grey: LINE,
                    });
                }
                (Kind::Quote, rows)
            }
            Block::Item {
                depth,
                marker,
                text,
            } => {
                let style = self.typo.style(Kind::Item);
                let depth = (*depth).min(5) as i32;
                let mw = if marker.is_empty() {
                    0
                } else {
                    self.widths.word(self.text, marker, &style) as i32
                };
                let x = INDENT * depth + (mw + 10).max(INDENT);
                let lines = self.flow(text, &style, (width as i32 - x).max(120) as u32, Al::Left);
                let mut rows = Self::rows_of(lines, x, index);
                if let (Some(first), false) = (rows.first_mut(), marker.is_empty()) {
                    first.ops.push(Op::Text {
                        x: x - mw - 10,
                        y: 0,
                        w: mw as u32,
                        text: marker.clone(),
                        style,
                    });
                }
                (Kind::Item, rows)
            }
            Block::Pre(t) => {
                let style = self.typo.style(Kind::Pre);
                let adv = (self.text.width("0000000000", &style) / 10).max(1);
                let per = ((width.saturating_sub(M as u32)) / adv).max(8) as usize;
                let h = line_h(&style);
                let mut rows = Vec::new();
                for line in t.lines() {
                    let chars: Vec<char> = line.replace('\t', "    ").chars().collect();
                    for piece in if chars.is_empty() {
                        vec![&chars[..]]
                    } else {
                        chars.chunks(per).collect()
                    } {
                        let s: String = piece.iter().collect();
                        let first = rows.is_empty();
                        rows.push(Row {
                            h,
                            gap: 0,
                            ops: vec![Op::Text {
                                x: M,
                                y: 0,
                                w: width - M as u32,
                                text: s,
                                style,
                            }],
                            links: Vec::new(),
                            keep: false,
                            block: index,
                            first,
                        });
                    }
                }
                (Kind::Pre, rows)
            }
            Block::Rule => {
                let ops = vec![Op::Fill {
                    r: Rect::new(width as i32 / 4, 4, width / 2, 1),
                    grey: LINE,
                }];
                (
                    Kind::Rule,
                    vec![Row {
                        h: 9,
                        gap: 0,
                        ops,
                        links: Vec::new(),
                        keep: false,
                        block: index,
                        first: true,
                    }],
                )
            }
            Block::Figure { src, w, h, caption } => {
                // Pictures are stored small (for a phone's column); here they may grow some.
                let scale = (width as f32 / *w as f32)
                    .min(self.page_h as f32 * 0.5 / *h as f32)
                    .min(1.6);
                let (pw, ph) = (
                    (*w as f32 * scale).round().max(1.0) as u32,
                    (*h as f32 * scale).round().max(1.0) as u32,
                );
                let r = Rect::new((width as i32 - pw as i32) / 2, 0, pw, ph);
                let mut rows = vec![Row {
                    h: ph,
                    gap: 0,
                    ops: vec![Op::Image {
                        r,
                        src: src.clone(),
                        formula: false,
                    }],
                    links: Vec::new(),
                    keep: !caption.is_empty(),
                    block: index,
                    first: true,
                }];
                let lines = self.flow(caption, &self.typo.style(Kind::Figure), width, Al::Center);
                let mut cap = Self::rows_of(lines, 0, index);
                if let Some(c) = cap.first_mut() {
                    c.gap = 6;
                    c.first = false;
                }
                rows.extend(cap);
                (Kind::Figure, rows)
            }
            Block::Table(t) => (Kind::Table, self.table(t, index, width)),
        }
    }

    // ---------------------------------------------------------------- tables

    /// One cell set `w` wide (text only, padding outside): its lines stacked, and its height.
    fn cell(
        &mut self,
        c: &Cell,
        style: &TextStyle,
        w: u32,
        align: Al,
    ) -> (Vec<Op>, Vec<(Rect, u32)>, u32) {
        let st = if c.head { style.weight(600) } else { *style };
        let (mut ops, mut links, mut y) = (Vec::new(), Vec::new(), 0i32);
        for mut l in self.flow(&c.text, &st, w, align) {
            l.ops.iter_mut().for_each(|o| o.shift(0, y));
            l.links.iter_mut().for_each(|(r, _)| r.y += y);
            ops.extend(l.ops);
            links.extend(l.links);
            y += l.h as i32;
        }
        (ops, links, y.max(0) as u32)
    }

    /// A table row from cells already placed: (x, width, cell). A rule is drawn under it.
    fn table_row(
        &mut self,
        cells: &[(i32, u32, &Cell, Al)],
        style: &TextStyle,
        width: u32,
        index: usize,
        first: bool,
    ) -> Row {
        let mut row = Row {
            block: index,
            first,
            ..Default::default()
        };
        let mut tall = 0u32;
        let mut parts = Vec::new();
        for (x, w, c, al) in cells {
            let inner = (*w as i32 - 2 * CELL_X).max(40) as u32;
            let (ops, links, h) = self.cell(c, style, inner, *al);
            tall = tall.max(h);
            parts.push((*x + CELL_X, ops, links));
        }
        row.h = tall + 2 * CELL_Y as u32 + 1;
        for (x, mut ops, mut links) in parts {
            ops.iter_mut().for_each(|o| o.shift(x, CELL_Y));
            links.iter_mut().for_each(|(r, _)| {
                r.x += x;
                r.y += CELL_Y;
            });
            row.ops.extend(ops);
            row.links.extend(links);
        }
        row.ops.push(Op::Fill {
            r: Rect::new(0, row.h as i32 - 1, width, 1),
            grey: LINE,
        });
        row
    }

    fn table(&mut self, t: &Table, index: usize, width: u32) -> Vec<Row> {
        let style = self.typo.style(Kind::Table);
        let mut rows = Vec::new();
        if !t.caption.is_empty() {
            let lines = self.flow(&t.caption, &style.weight(600), width, Al::Left);
            rows.extend(Self::rows_of(lines, 0, index));
            rows.iter_mut().for_each(|r| r.keep = true);
        }
        // A rule above the first row closes the table at the top.
        let top = |rows: &mut Vec<Row>| {
            let first = rows.is_empty();
            rows.push(Row {
                h: 1,
                gap: if first { 0 } else { 4 },
                ops: vec![Op::Fill {
                    r: Rect::new(0, 0, width, 1),
                    grey: LINE,
                }],
                links: Vec::new(),
                keep: true,
                block: index,
                first,
            });
        };
        let cols = t.columns();
        if t.facts || cols == 2 {
            top(&mut rows);
            // Names beside values. The names' column is as wide as its longest name, within
            // a fifth and two fifths of the page.
            let mut name_w = 0;
            for r in t.rows.iter().filter(|r| r.len() == 2) {
                name_w = name_w.max(self.natural(&r[0].text, &style.weight(600), width * 2 / 5));
            }
            let name_w = (name_w + 2 * CELL_X as u32).clamp(width / 5, width * 2 / 5);
            for r in &t.rows {
                let first = rows.is_empty();
                let row = match r.as_slice() {
                    [a, b] => self.table_row(
                        &[
                            (0, name_w, a, Al::Left),
                            (name_w as i32, width - name_w, b, Al::Left),
                        ],
                        &style,
                        width,
                        index,
                        first,
                    ),
                    // One cell across: a title, a picture or a heading inside the box.
                    cells => {
                        let w = width / cells.len().max(1) as u32;
                        let placed: Vec<_> = cells
                            .iter()
                            .enumerate()
                            .map(|(i, c)| {
                                (
                                    (i as u32 * w) as i32,
                                    w,
                                    c,
                                    if cells.len() == 1 {
                                        Al::Center
                                    } else {
                                        Al::Left
                                    },
                                )
                            })
                            .collect();
                        self.table_row(&placed, &style, width, index, first)
                    }
                };
                rows.push(row);
            }
            return rows;
        }
        if cols == 0 {
            return rows;
        }
        // Where each cell sits: a cell that spans rows keeps its columns in the rows below.
        let mut grid: Vec<Vec<(usize, &Cell)>> = Vec::new();
        let mut held = vec![0u8; cols + 60];
        for r in &t.rows {
            let mut placed = Vec::new();
            let mut col = 0;
            for c in r {
                while col < held.len() && held[col] > 0 {
                    col += 1;
                }
                placed.push((col, c));
                for k in col..(col + c.cols.max(1) as usize).min(held.len()) {
                    held[k] = c.rows.max(1);
                }
                col += c.cols.max(1) as usize;
            }
            held.iter_mut().for_each(|h| *h = h.saturating_sub(1));
            grid.push(placed);
        }
        let cols = grid
            .iter()
            .flatten()
            .map(|(col, c)| col + c.cols.max(1) as usize)
            .max()
            .unwrap_or(0);
        let pad = 2 * CELL_X as u32;
        if cols == 0 || width / (cols as u32) < MIN_COL {
            return self.records(t, index, width, rows);
        }
        // What each column wants (its longest line) and needs (its longest word).
        let cap = width * 3 / 5;
        let (mut want, mut need) = (vec![0u32; cols], vec![0u32; cols]);
        for (col, c) in grid.iter().flatten().filter(|(_, c)| c.cols <= 1) {
            let st = if c.head { style.weight(600) } else { style };
            want[*col] = want[*col].max(self.natural(&c.text, &st, cap) + pad);
            need[*col] = need[*col].max(self.widest_word(&c.text, &st, cap / 2) + pad);
        }
        want.iter_mut()
            .for_each(|w| *w = (*w).max(MIN_COL.min(width / cols as u32)));
        let total: u32 = want.iter().sum();
        let mut w = want.clone();
        if total > width {
            // Narrow columns keep what they want; the wide ones share what is left.
            let mut order: Vec<usize> = (0..cols).collect();
            order.sort_by_key(|i| want[*i]);
            let (mut left, mut n) = (width, cols as u32);
            for i in order {
                let share = left / n;
                w[i] = want[i].min(share.max(need[i].min(share + share / 3)));
                left = left.saturating_sub(w[i]);
                n -= 1;
            }
            if w.iter().sum::<u32>() > width {
                return self.records(t, index, width, rows);
            }
        } else if total * 5 >= width * 3 {
            // Nearly the page: fill it, each column growing in proportion.
            let mut used = 0;
            for i in 0..cols {
                w[i] = want[i] * width / total;
                used += w[i];
            }
            w[cols - 1] += width - used;
        }
        let x_of: Vec<i32> = w
            .iter()
            .scan(0i32, |x, cw| {
                let at = *x;
                *x += *cw as i32;
                Some(at)
            })
            .collect();
        let table_w: u32 = w.iter().sum();
        top(&mut rows);
        if let Some(Op::Fill { r, .. }) = rows.last_mut().and_then(|r| r.ops.first_mut()) {
            r.w = table_w;
        }
        for placed in &grid {
            let cells: Vec<(i32, u32, &Cell, Al)> = placed
                .iter()
                .filter(|(col, _)| *col < cols)
                .map(|(col, c)| {
                    let end = (col + c.cols.max(1) as usize).min(cols);
                    let cw: u32 = w[*col..end].iter().sum();
                    (
                        x_of[*col],
                        cw,
                        *c,
                        if c.cols > 1 && c.head {
                            Al::Center
                        } else {
                            Al::Left
                        },
                    )
                })
                .collect();
            let first = rows.is_empty();
            let mut row = self.table_row(&cells, &style, table_w, index, first);
            // The head of the table stays with its first row.
            row.keep = placed.iter().all(|(_, c)| c.head);
            rows.push(row);
        }
        rows
    }

    /// A table too wide for the page, row by row: each cell on a line under its column's name.
    fn records(&mut self, t: &Table, index: usize, width: u32, mut rows: Vec<Row>) -> Vec<Row> {
        let style = self.typo.style(Kind::Table);
        let head: Vec<String> = match t.rows.first() {
            Some(r) if r.iter().all(|c| c.head) => r
                .iter()
                .flat_map(|c| {
                    std::iter::repeat_n(crate::doc::plain(&c.text), c.cols.max(1) as usize)
                })
                .collect(),
            _ => Vec::new(),
        };
        let skip = usize::from(!head.is_empty());
        for r in t.rows.iter().skip(skip) {
            let mut col = 0;
            let mut any = false;
            for c in r {
                let name = head.get(col).filter(|n| !n.is_empty());
                col += c.cols.max(1) as usize;
                if c.text.is_empty() {
                    continue;
                }
                let mut inl: Vec<Inline> = Vec::new();
                if let Some(n) = name {
                    inl.push(Inline::Text {
                        text: format!("{n}: "),
                        style: Style {
                            bold: true,
                            ..Default::default()
                        },
                        link: None,
                    });
                }
                inl.extend(c.text.iter().map(|i| {
                    if *i == Inline::Break {
                        Inline::Text {
                            text: " \u{b7} ".into(),
                            style: Style::default(),
                            link: None,
                        }
                    } else {
                        i.clone()
                    }
                }));
                let lines = self.flow(&inl, &style, width.saturating_sub(CELL_X as u32), Al::Left);
                let mut set = Self::rows_of(lines, CELL_X, index);
                if let Some(f) = set.first_mut() {
                    f.first = rows.is_empty();
                    f.gap = if any { 2 } else { CELL_Y as u32 };
                }
                set.iter_mut().for_each(|r| r.keep = false);
                rows.extend(set);
                any = true;
            }
            if any {
                rows.push(Row {
                    h: CELL_Y as u32 + 1,
                    gap: 0,
                    ops: vec![Op::Fill {
                        r: Rect::new(0, CELL_Y, width, 1),
                        grey: LINE,
                    }],
                    links: Vec::new(),
                    keep: false,
                    block: index,
                    first: false,
                });
            }
        }
        rows
    }
}

/// Sets a document into pages, a block at a time.
pub struct Layouter {
    pub doc: Rc<Doc>,
    pub typo: Typo,
    pub w: u32,
    pub h: u32,
    next: usize,
    before: Option<Kind>,
    cur: Vec<Row>,
    y: u32,
    pub pages: Vec<Page>,
    pub done: bool,
    widths: Widths,
    /// The page each block begins on, as far as set.
    starts: Vec<u32>,
}

impl Layouter {
    pub fn new(doc: Rc<Doc>, typo: Typo, w: u32, h: u32) -> Layouter {
        let n = doc.blocks.len();
        Layouter {
            doc,
            typo,
            w,
            h,
            next: 0,
            before: None,
            cur: Vec::new(),
            y: 0,
            pages: Vec::new(),
            done: false,
            widths: Widths::default(),
            starts: vec![u32::MAX; n],
        }
    }

    fn close_page(&mut self) {
        let mut page = Page {
            block: self.cur.first().map_or(0, |r| r.block),
            ..Default::default()
        };
        let mut y = 0i32;
        let at = self.pages.len() as u32;
        for (i, mut r) in std::mem::take(&mut self.cur).into_iter().enumerate() {
            if i > 0 {
                y += r.gap as i32;
            }
            r.ops.iter_mut().for_each(|o| o.shift(0, y));
            r.links.iter_mut().for_each(|(l, _)| l.y += y);
            if r.first && self.starts[r.block] == u32::MAX {
                self.starts[r.block] = at;
            }
            page.ops.extend(r.ops);
            page.links.extend(r.links);
            y += r.h as i32;
        }
        self.pages.push(page);
        self.y = 0;
    }

    fn add(&mut self, row: Row) {
        let gap = if self.cur.is_empty() { 0 } else { row.gap };
        if !self.cur.is_empty() && self.y + gap + row.h > self.h {
            // The page is full. Rows that must not end a page go on with this one, unless
            // that would leave the page empty (or they would not fit the next either).
            let mut carry = Vec::new();
            while self.cur.len() > 1 && self.cur.last().is_some_and(|r| r.keep) {
                carry.insert(0, self.cur.pop().unwrap());
            }
            let carried: u32 = carry.iter().map(|r| r.h + r.gap).sum();
            if carried + row.h > self.h {
                self.cur.append(&mut carry);
            }
            self.close_page();
            for r in carry {
                self.y += if self.cur.is_empty() { 0 } else { r.gap } + r.h;
                self.cur.push(r);
            }
            if !self.cur.is_empty() && self.y + row.gap + row.h > self.h {
                self.close_page();
            }
        }
        self.y += if self.cur.is_empty() { 0 } else { row.gap } + row.h;
        self.cur.push(row);
    }

    /// Set the next block. False when there is none left.
    pub fn step(&mut self, text: &mut Text) -> bool {
        if self.done {
            return false;
        }
        let doc = self.doc.clone();
        let Some(b) = doc.blocks.get(self.next) else {
            if !self.cur.is_empty() || self.pages.is_empty() {
                self.close_page();
            }
            self.done = true;
            return false;
        };
        let (kind, mut rows) = Setter {
            text,
            widths: &mut self.widths,
            typo: self.typo,
            page_h: self.h,
        }
        .block(b, self.next, self.w);
        if let Some(first) = rows.first_mut() {
            first.gap = self.before.map_or(0, |k| self.typo.gap(k, kind));
            first.first = true;
            self.before = Some(kind);
        }
        for mut r in rows {
            // Taller than a page (a huge table row): shown as far as the page goes.
            r.h = r.h.min(self.h);
            self.add(r);
        }
        self.next += 1;
        true
    }

    /// Whether page `page` is set, and it is known whether another follows.
    fn has(&self, page: usize) -> bool {
        self.done || self.pages.len() > page + 1
    }

    /// Set as far as page `page` needs.
    pub fn ensure_page(&mut self, text: &mut Text, page: usize) {
        while !self.has(page) && self.step(text) {}
        if !self.has(page) {
            self.step(text);
        }
    }

    /// Set until `block` is on a page; that page.
    pub fn page_of(&mut self, text: &mut Text, block: usize) -> usize {
        let block = block.min(self.starts.len().saturating_sub(1));
        while !self.done && self.starts.get(block).is_none_or(|p| *p == u32::MAX) {
            self.step(text);
        }
        if !self.done {
            self.step(text);
        }
        // A block that set to nothing (an empty table): the next one that begins somewhere.
        self.starts
            .get(block..)
            .into_iter()
            .flatten()
            .find(|p| **p != u32::MAX)
            .map_or(self.pages.len().saturating_sub(1), |p| *p as usize)
    }

    /// Set for about `budget`; true when all is set.
    pub fn work(&mut self, text: &mut Text, budget: std::time::Duration) -> bool {
        let t0 = std::time::Instant::now();
        while !self.done && t0.elapsed() < budget {
            self.step(text);
        }
        self.done
    }

    pub fn finish(&mut self, text: &mut Text) {
        while !self.done {
            self.step(text);
        }
    }

    /// The link at (x, y) of page `page`, or the nearest within a finger's reach.
    pub fn link_at(&self, page: usize, x: i32, y: i32) -> Option<(u32, Rect)> {
        const REACH: i32 = 14;
        let p = self.pages.get(page)?;
        let dist = |r: &Rect| {
            let dx = (r.x - x).max(x - r.right()).max(0);
            let dy = (r.y - y).max(y - r.bottom()).max(0);
            dx.max(dy)
        };
        p.links
            .iter()
            .map(|(r, l)| (dist(r), *l, *r))
            .filter(|(d, _, _)| *d <= REACH)
            .min_by_key(|(d, _, _)| *d)
            .map(|(_, l, r)| (l, r))
    }
}
