//! The article page: an article's blocks set in type and cut into screen pages (no
//! scrolling on e-ink), and the widget that draws one page.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::text::Text;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx as WCx, TextAlign, Widget};
use rosie_app::rosie_ui::Rect;

use crate::html::Block;
use crate::store::TextSize;

/// What a piece of text on the page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Title,
    /// Feed, author, date under the title.
    Meta,
    Heading,
    Para,
    Quote,
    Item,
    Pre,
    Rule,
}

/// A piece of text on a page: a whole block, or the part of one that fits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub kind: Kind,
    pub text: String,
}

impl Piece {
    pub fn new(kind: Kind, text: impl Into<String>) -> Piece {
        Piece {
            kind,
            text: text.into(),
        }
    }
}

pub type Page = Vec<Piece>;

/// An article as pieces: title, meta line, then its blocks.
pub fn pieces(title: &str, meta: &str, blocks: &[Block]) -> Vec<Piece> {
    let mut out = vec![Piece::new(Kind::Title, title)];
    if !meta.is_empty() {
        out.push(Piece::new(Kind::Meta, meta));
    }
    out.extend(blocks.iter().map(|b| match b {
        Block::Heading(t) => Piece::new(Kind::Heading, t.as_str()),
        Block::Para(t) => Piece::new(Kind::Para, t.as_str()),
        Block::Quote(t) => Piece::new(Kind::Quote, t.as_str()),
        Block::Item(t) => Piece::new(Kind::Item, t.as_str()),
        Block::Pre(t) => Piece::new(Kind::Pre, t.as_str()),
        Block::Rule => Piece::new(Kind::Rule, ""),
    }));
    out
}

/// The type an article is set in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typo {
    pub size: TextSize,
    pub serif: bool,
}

/// Height of a rule with the space around it.
const RULE_H: u32 = 9;
/// Left indent of quotes (a bar is drawn in it) and list items.
const INDENT: i32 = 28;

impl Typo {
    fn body_pt(&self) -> f32 {
        match self.size {
            TextSize::Small => 10.5,
            TextSize::Medium => 12.0,
            TextSize::Large => 14.0,
            TextSize::Huge => 16.5,
        }
    }

    pub fn style(&self, kind: Kind) -> TextStyle {
        let family = if self.serif {
            Family::Serif
        } else {
            Family::Sans
        };
        let pt = self.body_pt();
        let lh = if self.serif { 1.42 } else { 1.38 };
        match kind {
            Kind::Title => TextStyle::new(Family::Serif, pt + 6.0, 600, 1.18),
            Kind::Meta => TextStyle::new(Family::Sans, 9.5, 400, 1.3).color(INK_2),
            Kind::Heading => TextStyle::new(family, pt + 1.5, 700, 1.25),
            Kind::Para | Kind::Item | Kind::Rule => TextStyle::new(family, pt, 400, lh),
            Kind::Quote => TextStyle::new(family, pt, 400, lh).color(INK_2),
            Kind::Pre => TextStyle::new(Family::Mono, pt - 2.5, 400, 1.3),
        }
    }

    /// Left indent of a kind, in px.
    pub fn indent(&self, kind: Kind) -> i32 {
        match kind {
            Kind::Quote | Kind::Item => INDENT,
            Kind::Pre => M,
            _ => 0,
        }
    }

    /// Height of one body line, in px.
    pub fn body_line(&self) -> u32 {
        let s = self.style(Kind::Para);
        (s.px() * s.line_height).ceil() as u32
    }

    /// Space between a piece and the one before it on the page.
    pub fn gap(&self, before: Kind, kind: Kind) -> u32 {
        let para = (self.body_line() as f32 * 0.55).round() as u32;
        match (before, kind) {
            (Kind::Pre, Kind::Pre) => 0,
            (Kind::Title, Kind::Meta) => 6,
            (Kind::Meta, _) | (Kind::Title, _) => para + 8,
            (Kind::Item, Kind::Item) => para / 2,
            (_, Kind::Heading) => para + para / 2,
            (Kind::Heading, _) => para / 2 + 2,
            _ => para,
        }
    }
}

/// Height of a piece set at `width`.
pub fn height(text: &mut Text, p: &Piece, typo: Typo, width: u32) -> u32 {
    if p.kind == Kind::Rule {
        return RULE_H;
    }
    let w = (width as i32 - typo.indent(p.kind)).max(40) as u32;
    text.measure(&p.text, &typo.style(p.kind), Some(w), None).1
}

/// Scripts written without spaces, in full-width characters.
fn is_wide(c: char) -> bool {
    ('\u{2e80}'..='\u{9fff}').contains(&c)
        || ('\u{ac00}'..='\u{d7af}').contains(&c)
        || ('\u{f900}'..='\u{faff}').contains(&c)
        || ('\u{ff00}'..='\u{ffef}').contains(&c)
}

/// Byte offsets where `s` may be cut: after each run of spaces, and between CJK characters
/// (which have no spaces).
fn cut_points(s: &str) -> Vec<usize> {
    let wide = is_wide;
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    for (i, c) in s.char_indices() {
        if let Some(p) = prev {
            if (p == ' ' && c != ' ') || (i > 0 && c != ' ' && p != ' ' && (wide(c) || wide(p))) {
                out.push(i);
            }
        }
        prev = Some(c);
    }
    out
}

/// How a piece goes into the room left on a page.
enum Fit {
    /// All of it, this tall.
    All(u32),
    /// Its first part fits; the rest goes on.
    Part(Piece, Piece),
    /// Not even its first word.
    Nothing,
}

/// Fit `p` into `room` px of height. Long text is never measured whole: a measurement
/// costs time in proportion to its length, and an article can be one endless paragraph. The
/// search starts from an estimate of how much fits and measures about a page of text a
/// handful of times.
fn fit(text: &mut Text, p: &Piece, typo: Typo, width: u32, room: u32) -> Fit {
    let len = p.text.len();
    let w = (width as i32 - typo.indent(p.kind)).max(40) as u32;
    let style = typo.style(p.kind);
    let line = text.measure("0", &style, None, Some(1)).1.max(1);
    // Characters a page of this room holds, from the width of a digit (about the average
    // of Latin text); wide scripts take twice that.
    let digit = (text.width("0000000000", &style) / 10).max(1);
    let lines = (room / line).max(1) as usize;
    // Only the start of a long text is looked at: about three times what can fit.
    let mut limit = len.min(lines * (w / digit).max(1) as usize * 4 * 3);
    while !p.text.is_char_boundary(limit) {
        limit += 1;
    }
    let start = &p.text[..limit];
    let whole = limit == len;
    let chars = start.chars().count().max(1);
    let wide = start.chars().filter(|c| is_wide(*c)).count();
    let per_line = ((w / digit).max(1) as usize * chars / (chars + wide)).max(1);
    let est = lines * per_line * limit / chars; // in bytes
    if !splittable(p.kind) || len <= est / 2 {
        let h = height(text, p, typo, width);
        if h <= room {
            return Fit::All(h);
        }
        if !splittable(p.kind) {
            return Fit::Nothing;
        }
    }
    let cuts = cut_points(start);
    if cuts.is_empty() {
        return if whole && height(text, p, typo, width) <= room {
            Fit::All(height(text, p, typo, width))
        } else {
            Fit::Nothing
        };
    }
    // Candidate `i` is the text up to `cuts[i]`; candidate `cuts.len()` is all of it (only
    // a candidate when all of it was looked at).
    let n = if whole { cuts.len() } else { cuts.len() - 1 };
    let end = |i: usize| if i >= cuts.len() { len } else { cuts[i] };
    let at_bytes = |bytes: usize| cuts.partition_point(|&c| c <= bytes).min(n);
    let tall = |text: &mut Text, i: usize| {
        height(
            text,
            &Piece::new(p.kind, p.text[..end(i)].trim_end()),
            typo,
            width,
        )
    };
    // `lo`: the longest candidate known to fit; `hi`: the shortest known not to.
    let (mut lo, mut hi): (Option<usize>, usize) = (None, n + 1);
    let mut probe = at_bytes(est * 9 / 10);
    loop {
        let h = tall(text, probe);
        if h <= room {
            if probe >= n && whole {
                return Fit::All(h);
            }
            lo = Some(probe);
            if probe >= n {
                break;
            }
            // Grow by a quarter (at least one candidate) while it fits.
            let next = at_bytes(end(probe) * 5 / 4).max(probe + 1).min(n);
            if next >= hi {
                break;
            }
            probe = next;
        } else {
            hi = probe;
            if probe == 0 {
                return Fit::Nothing;
            }
            if lo.is_some() {
                break;
            }
            probe = at_bytes(end(probe) * 3 / 4).min(probe - 1);
        }
    }
    let mut lo = lo.unwrap_or(0);
    // The last candidate that fits lies in lo..hi.
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if tall(text, mid) <= room {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let at = end(lo);
    Fit::Part(
        Piece::new(p.kind, p.text[..at].trim_end()),
        Piece::new(p.kind, &p.text[at..]),
    )
}

fn splittable(k: Kind) -> bool {
    matches!(k, Kind::Para | Kind::Quote | Kind::Item)
}

/// Cut pieces into pages `width` x `height` px. A paragraph that does not fit continues on
/// the next page; a heading is not left alone at the foot of a page. Always at least one page.
pub fn paginate(text: &mut Text, all: &[Piece], typo: Typo, width: u32, page_h: u32) -> Vec<Page> {
    let line = typo.body_line();
    let mut pages: Vec<Page> = Vec::new();
    let mut cur: Page = Vec::new();
    let mut y: u32 = 0;
    let mut queue: VecDeque<Piece> = all
        .iter()
        .filter(|p| p.kind == Kind::Rule || !p.text.is_empty())
        .cloned()
        .collect();
    while let Some(p) = queue.pop_front() {
        let gap = cur.last().map_or(0, |l| typo.gap(l.kind, p.kind));
        let room = page_h.saturating_sub(y + gap);
        // A paragraph is only started near the foot of a page if two lines of it fit.
        let may_split = splittable(p.kind) && (cur.is_empty() || room >= 2 * line);
        match fit(text, &p, typo, width, room) {
            Fit::All(h) => {
                // Room for a heading and two lines of what follows, or it moves on.
                let stranded = p.kind == Kind::Heading
                    && !cur.is_empty()
                    && y + gap + h + typo.gap(Kind::Heading, Kind::Para) + 2 * line > page_h;
                if !stranded {
                    y += gap + h;
                    cur.push(p);
                    continue;
                }
            }
            Fit::Part(head, tail) if may_split => {
                cur.push(head);
                pages.push(std::mem::take(&mut cur));
                y = 0;
                queue.push_front(tail);
                continue;
            }
            _ => {}
        }
        if cur.is_empty() {
            // Taller than a page and cannot be cut (one endless word, a huge title): show
            // what fits rather than loop.
            pages.push(vec![p]);
        } else {
            pages.push(std::mem::take(&mut cur));
            queue.push_front(p);
        }
        y = 0;
    }
    if !cur.is_empty() || pages.is_empty() {
        pages.push(cur);
    }
    pages
}

/// The pages of the article shown, shared between the app (which needs the page count) and
/// the widget (which has the text engine at layout time).
#[derive(Default)]
pub struct Laid {
    pub pages: Vec<Page>,
    /// What `pages` was made for: content stamp, type, width, height.
    key: Option<(u64, Typo, u32, u32)>,
}

pub type Shared = Rc<RefCell<Laid>>;

/// Height of the page footer ("Page 2 of 7" between two arrows).
pub const FOOT_H: u32 = TARGET;

/// Draws one page of an article with its footer. A tap on the left third asks for the
/// previous page, a tap elsewhere for the next one (no pressed flash: the page turn is the
/// feedback). The page count is only known here, at layout time, so the footer is drawn here.
pub struct PageView<M> {
    pub pieces: Rc<Vec<Piece>>,
    /// Changes whenever `pieces` does.
    pub stamp: u64,
    pub typo: Typo,
    pub page: usize,
    pub laid: Shared,
    pub prev: M,
    pub next: M,
    /// There is an article before / after this one (the arrows stay dark on the first and last page).
    pub has_prev: bool,
    pub has_next: bool,
    pub r: Rect,
}

impl<M> PageView<M> {
    fn text_h(&self) -> u32 {
        self.r.h.saturating_sub(FOOT_H + S as u32)
    }
}

impl<M: Clone> Widget<M> for PageView<M> {
    fn measure(&mut self, _: &mut WCx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, max_h)
    }

    fn layout(&mut self, cx: &mut WCx, r: Rect) {
        self.r = r;
        let h = self.text_h();
        let key = Some((self.stamp, self.typo, r.w, h));
        let mut laid = self.laid.borrow_mut();
        if laid.key != key {
            laid.pages = paginate(cx.text, &self.pieces, self.typo, r.w, h);
            laid.key = key;
        }
    }

    fn draw(&self, cx: &mut WCx, c: &mut Canvas) {
        let laid = self.laid.borrow();
        let n = laid.pages.len().max(1);
        let at = self.page.min(n - 1);
        let r = self.r;
        // Footer.
        let fy = r.bottom() - FOOT_H as i32;
        let label = format!("Page {} of {n}", at + 1);
        let st = LABEL.color(INK_2);
        let (_, lh) = cx.text.measure(&label, &st, Some(r.w), Some(1));
        cx.text.draw(
            c,
            &label,
            &st,
            Rect::new(r.x, fy + (FOOT_H as i32 - lh as i32) / 2, r.w, lh + lh / 4),
            TextAlign::Center,
            Some(1),
        );
        let arrow = |x: i32| Rect::new(x, fy + (FOOT_H as i32 - ICON as i32) / 2, ICON, ICON);
        let grey = |on: bool| if on { INK } else { LINE };
        rosie_app::icons::draw(
            c,
            rosie_app::Icon::Back,
            arrow(r.x),
            grey(at > 0 || self.has_prev),
        );
        rosie_app::icons::draw(
            c,
            rosie_app::Icon::Forward,
            arrow(r.right() - ICON as i32),
            grey(at + 1 < n || self.has_next),
        );
        let Some(page) = laid.pages.get(at) else {
            return;
        };
        let mut y = r.y;
        let mut before: Option<Kind> = None;
        for p in page {
            if let Some(b) = before {
                y += self.typo.gap(b, p.kind) as i32;
            }
            let h = height(cx.text, p, self.typo, r.w);
            let indent = self.typo.indent(p.kind);
            match p.kind {
                Kind::Rule => c.fill_rect(
                    Rect::new(r.x + r.w as i32 / 4, y + RULE_H as i32 / 2, r.w / 2, 1),
                    LINE,
                ),
                kind => {
                    if kind == Kind::Quote {
                        c.fill_rect(Rect::new(r.x + 6, y + 2, 4, h.saturating_sub(4)), LINE);
                    }
                    let w = (r.w as i32 - indent).max(40) as u32;
                    // Room below the last line for descenders.
                    cx.text.draw(
                        c,
                        &p.text,
                        &self.typo.style(kind),
                        Rect::new(r.x + indent, y, w, h + 8),
                        TextAlign::Left,
                        None,
                    );
                }
            }
            y += h as i32;
            before = Some(p.kind);
        }
    }

    fn rect(&self) -> Rect {
        self.r
    }

    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        if !self.r.contains(x, y) {
            return None;
        }
        let m = if x < self.r.x + self.r.w as i32 / 3 {
            self.prev.clone()
        } else {
            self.next.clone()
        };
        // An empty rect: nothing is inverted.
        Some((m, Rect::new(x, y, 0, 0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TYPO: Typo = Typo {
        size: TextSize::Medium,
        serif: true,
    };
    const W: u32 = 745;
    const H: u32 = 900;

    fn words(n: usize) -> String {
        (0..n)
            .map(|i| format!("word{i}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn page_height(text: &mut Text, page: &Page) -> u32 {
        let mut y = 0;
        let mut before = None;
        for p in page {
            if let Some(b) = before {
                y += TYPO.gap(b, p.kind);
            }
            y += height(text, p, TYPO, W);
            before = Some(p.kind);
        }
        y
    }

    #[test]
    fn short_articles_are_one_page() {
        let mut text = Text::new();
        let all = pieces(
            "Title",
            "Feed · 3 h ago",
            &[
                Block::Para("Hello.".into()),
                Block::Rule,
                Block::Item("• one".into()),
            ],
        );
        let pages = paginate(&mut text, &all, TYPO, W, H);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0], all);
        assert_eq!(paginate(&mut text, &[], TYPO, W, H).len(), 1);
    }

    #[test]
    fn long_paragraphs_continue_on_the_next_page_without_losing_words() {
        let mut text = Text::new();
        let body = words(1500);
        let all = pieces(
            "A long one",
            "",
            &[Block::Para(body.clone()), Block::Para("The end.".into())],
        );
        let pages = paginate(&mut text, &all, TYPO, W, H);
        assert!(pages.len() >= 4, "{} pages", pages.len());
        for (i, p) in pages.iter().enumerate() {
            let h = page_height(&mut text, p);
            assert!(h <= H, "page {i} is {h} px");
            // Every page but the last is well filled.
            if i + 1 < pages.len() {
                assert!(h + 2 * TYPO.body_line() > H, "page {i} is only {h} px");
            }
        }
        let joined: Vec<String> = pages
            .iter()
            .flatten()
            .filter(|p| p.kind == Kind::Para)
            .map(|p| p.text.clone())
            .collect();
        assert_eq!(joined.join(" "), format!("{body} The end."));
    }

    #[test]
    fn a_heading_is_not_left_at_the_foot_of_a_page() {
        let mut text = Text::new();
        // Fill the page to within a line or two, then a heading and a paragraph.
        let line = TYPO.body_line();
        let mut blocks = Vec::new();
        let mut used = 0;
        while used + 3 * line < H {
            blocks.push(Block::Pre("x".into()));
            used += height(&mut text, &Piece::new(Kind::Pre, "x"), TYPO, W);
        }
        blocks.push(Block::Heading("Next part".into()));
        blocks.push(Block::Para(words(60)));
        let all: Vec<Piece> = pieces("", "", &blocks).into_iter().skip(1).collect();
        let pages = paginate(&mut text, &all, TYPO, W, H);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[1][0].kind, Kind::Heading);
    }

    #[test]
    fn text_without_spaces_and_cjk_do_not_loop() {
        let mut text = Text::new();
        let endless = "x".repeat(20_000);
        let pages = paginate(&mut text, &[Piece::new(Kind::Para, endless)], TYPO, W, H);
        assert!(!pages.is_empty() && pages.len() < 5);
        // (A short page: the bundled fonts have no CJK glyphs and measuring those is slow.)
        let cjk = "日本語のテキスト".repeat(40);
        let pages = paginate(
            &mut text,
            &[Piece::new(Kind::Para, cjk.clone())],
            TYPO,
            W,
            150,
        );
        assert!(pages.len() >= 2);
        let joined: String = pages.iter().flatten().map(|p| p.text.as_str()).collect();
        assert_eq!(joined, cjk);
    }

    #[test]
    fn cut_points_are_after_spaces() {
        assert_eq!(cut_points("ab cd  ef"), vec![3, 7]);
        assert_eq!(cut_points("abc"), Vec::<usize>::new());
        assert_eq!(cut_points("a日本"), vec![1, 4]);
    }

    #[test]
    fn bigger_type_makes_more_pages() {
        let mut text = Text::new();
        let all = pieces("T", "", &[Block::Para(words(900))]);
        let small = paginate(
            &mut text,
            &all,
            Typo {
                size: TextSize::Small,
                serif: true,
            },
            W,
            H,
        )
        .len();
        let huge = paginate(
            &mut text,
            &all,
            Typo {
                size: TextSize::Huge,
                serif: true,
            },
            W,
            H,
        )
        .len();
        assert!(huge > small, "{small} vs {huge}");
    }
}
