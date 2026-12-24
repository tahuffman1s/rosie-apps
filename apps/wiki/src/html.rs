//! A page of a wiki (the HTML that mwoffliner writes into ZIM files) to a [`Doc`]: what is
//! text stays, with its emphasis and its links; what is furniture of the web page (edit
//! links, navigation boxes, reference marks, style sheets) goes.

use std::collections::HashMap;

use crate::doc::{plain, Block, Cell, Doc, Inline, Style, Table, Target};
use crate::markup::{self, Child, Node, Token};

/// Most blocks kept from one page.
const MAX_BLOCKS: usize = 30_000;
/// Deepest nesting of elements kept; deeper ones are flattened into their parent.
const MAX_DEPTH: usize = 220;

const VOID: [&str; 14] = [
    "br", "img", "hr", "meta", "link", "input", "wbr", "col", "source", "area", "base", "embed",
    "track", "param",
];
/// Elements that end an open paragraph.
const ENDS_P: [&str; 30] = [
    "p",
    "div",
    "ul",
    "ol",
    "dl",
    "table",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "blockquote",
    "pre",
    "hr",
    "figure",
    "section",
    "details",
    "summary",
    "center",
    "header",
    "footer",
    "aside",
    "article",
    "nav",
    "form",
    "fieldset",
    "address",
    "main",
    "figcaption",
];
/// Elements never shown.
const SKIP: [&str; 17] = [
    "head", "script", "style", "noscript", "template", "math", "svg", "audio", "video", "iframe",
    "object", "form", "button", "input", "select", "map", "nav",
];
/// Classes of page furniture.
const SKIP_CLASS: [&str; 34] = [
    "mw-editsection",
    "navbox",
    "navbox-styles",
    "vertical-navbox",
    "sidebar",
    "noprint",
    "metadata",
    "ambox",
    "mw-empty-elt",
    "reflist",
    "references",
    "mw-references-wrap",
    "refbegin",
    "reference",
    "mw-ref",
    "mw-cite-backlink",
    "catlinks",
    "printfooter",
    "toc",
    "portal",
    "portalbox",
    "sistersitebox",
    "side-box",
    "authority-control",
    "shortdescription",
    "nomobile",
    "mw-jump-link",
    "mw-indicators",
    "stub",
    "thumbcaption-magnify",
    "magnify",
    "mwe-math-mathml-inline",
    "mwe-math-mathml-display",
    "mwe-math-mathml-a11y",
];

// ---------------------------------------------------------------- the tree

/// Parse HTML into a tree, closing what pages leave open (`<p>`, `<li>`, table cells).
pub fn tree(html: &str) -> Node {
    let mut stack: Vec<Node> = vec![Node {
        name: "#root".into(),
        ..Default::default()
    }];
    fn close(stack: &mut Vec<Node>) {
        if stack.len() > 1 {
            let n = stack.pop().unwrap();
            stack.last_mut().unwrap().children.push(Child::Node(n));
        }
    }
    // Close open elements down to and including the nearest `name`, not looking past `stop`.
    fn close_to(stack: &mut Vec<Node>, names: &[&str], stop: &[&str]) {
        let Some(at) = stack
            .iter()
            .rposition(|n| names.contains(&n.name.as_str()) || stop.contains(&n.name.as_str()))
        else {
            return;
        };
        if names.contains(&stack[at].name.as_str()) {
            while stack.len() > at {
                close(stack);
            }
        }
    }
    for t in markup::html(html) {
        match t {
            Token::Text(s) | Token::CData(s) => {
                stack.last_mut().unwrap().children.push(Child::Text(s))
            }
            Token::Open { name, attrs, empty } => {
                let n = name.as_str();
                const CELLS: [&str; 3] = ["td", "th", "table"];
                if ENDS_P.contains(&n)
                    || n == "li"
                    || n == "dt"
                    || n == "dd"
                    || n == "tr"
                    || n == "td"
                    || n == "th"
                {
                    close_to(&mut stack, &["p"], &CELLS);
                }
                match n {
                    "li" => close_to(&mut stack, &["li"], &["ul", "ol", "td", "th", "table"]),
                    "dt" | "dd" => {
                        close_to(&mut stack, &["dt", "dd"], &["dl", "td", "th", "table"])
                    }
                    "tr" => close_to(&mut stack, &["tr"], &["table"]),
                    "td" | "th" => close_to(&mut stack, &["td", "th"], &["tr", "table"]),
                    "tbody" | "thead" | "tfoot" => {
                        close_to(&mut stack, &["tbody", "thead", "tfoot"], &["table"])
                    }
                    _ => {}
                }
                let node = Node {
                    name,
                    attrs,
                    children: Vec::new(),
                };
                if empty || VOID.contains(&node.name.as_str()) || stack.len() > MAX_DEPTH {
                    stack.last_mut().unwrap().children.push(Child::Node(node));
                } else {
                    stack.push(node);
                }
            }
            Token::Close { name } => {
                if let Some(at) = stack.iter().rposition(|n| n.name == name) {
                    if at > 0 {
                        while stack.len() > at {
                            close(&mut stack);
                        }
                    }
                }
            }
        }
    }
    while stack.len() > 1 {
        close(&mut stack);
    }
    stack.pop().unwrap()
}

fn classes(n: &Node) -> impl Iterator<Item = &str> {
    n.attr("class").unwrap_or("").split_ascii_whitespace()
}

fn has_class(n: &Node, c: &str) -> bool {
    classes(n).any(|k| k == c)
}

fn hidden(n: &Node) -> bool {
    if SKIP.contains(&n.name.as_str()) || classes(n).any(|c| SKIP_CLASS.contains(&c)) {
        return true;
    }
    if n.name == "sup" && classes(n).any(|c| c.starts_with("reference") || c == "noprint") {
        return true;
    }
    let style: String = n
        .attr("style")
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    style.contains("display:none") || style.contains("visibility:hidden")
}

/// The first descendant with this element name.
fn find<'a>(n: &'a Node, name: &str) -> Option<&'a Node> {
    for c in n.nodes() {
        if hidden(c) {
            continue;
        }
        if c.name == name {
            return Some(c);
        }
        if let Some(f) = find(c, name) {
            return Some(f);
        }
    }
    None
}

fn find_class<'a>(n: &'a Node, class: &str) -> Option<&'a Node> {
    for c in n.nodes() {
        if has_class(c, class) {
            return Some(c);
        }
        if let Some(f) = find_class(c, class) {
            return Some(f);
        }
    }
    None
}

// ---------------------------------------------------------------- the walk

/// What the text being gathered will become.
#[derive(Clone, Debug, PartialEq)]
enum Run {
    Para,
    Quote,
    Note,
    /// An item of a list at this depth, with this marker until its first text is out.
    Item(u8, String),
}

struct Walker<'a> {
    doc: Doc,
    cur: Vec<Inline>,
    run: Run,
    style: Style,
    link: Option<u32>,
    link_ids: HashMap<String, u32>,
    /// Depth of the list being walked (0: none).
    depth: u8,
    /// In a table cell: blocks become lines of the cell.
    cell: bool,
    pre: bool,
    /// Inside a stack of super- and subscript (chemical formulas): a line break there is
    /// not a break of the line.
    stacked: u8,
    /// Whether the archive has the picture at this address (as written in the page).
    has: &'a dyn Fn(&str) -> bool,
}

/// A length in `style` (`width: 9.02ex`), in hundredths of its unit.
fn style_len(style: &str, prop: &str, unit: &str) -> Option<u32> {
    for decl in style.split(';') {
        let Some((k, v)) = decl.split_once(':') else {
            continue;
        };
        if k.trim().eq_ignore_ascii_case(prop) {
            let v = v.trim().strip_suffix(unit)?;
            return v
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|f| *f > 0.0 && *f < 1000.0)
                .map(|f| (f * 100.0) as u32);
        }
    }
    None
}

/// The TeX of a formula as its picture's `alt` has it, without the wrapper.
fn tex(alt: &str) -> String {
    let t = alt.trim();
    let t = t
        .strip_prefix("{\\displaystyle")
        .and_then(|r| r.strip_suffix('}'))
        .unwrap_or(t);
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Walker<'_> {
    fn ends_open(&self) -> bool {
        match self.cur.last() {
            None | Some(Inline::Break) => true,
            Some(Inline::Text { text, .. }) => text.ends_with(' '),
            Some(Inline::Image { .. }) => false,
        }
    }

    fn text(&mut self, s: &str) {
        if self.pre {
            self.push_text(s.to_string());
            return;
        }
        let mut out = String::with_capacity(s.len());
        let mut space = self.ends_open();
        for c in s.chars() {
            // A no-break space stays one; other white space collapses.
            if c.is_whitespace() && c != '\u{a0}' {
                if !space {
                    out.push(' ');
                    space = true;
                }
            } else if c != '\u{200b}' && c != '\u{feff}' {
                out.push(c);
                space = false;
            }
        }
        if !out.is_empty() {
            self.push_text(out);
        }
    }

    fn push_text(&mut self, s: String) {
        if let Some(Inline::Text { text, style, link }) = self.cur.last_mut() {
            if *style == self.style && *link == self.link {
                text.push_str(&s);
                return;
            }
        }
        self.cur.push(Inline::Text {
            text: s,
            style: self.style,
            link: self.link,
        });
    }

    fn br(&mut self) {
        if !matches!(self.cur.last(), None | Some(Inline::Break)) {
            self.trim_end();
            self.cur.push(Inline::Break);
        }
    }

    fn trim_end(&mut self) {
        loop {
            match self.cur.last_mut() {
                Some(Inline::Break) => {
                    self.cur.pop();
                }
                Some(Inline::Text { text, .. }) => {
                    let t = text.trim_end_matches(' ').len();
                    text.truncate(t);
                    if !text.is_empty() {
                        break;
                    }
                    self.cur.pop();
                }
                _ => break,
            }
        }
    }

    /// Take the text gathered so far, trimmed.
    fn take(&mut self) -> Vec<Inline> {
        self.trim_end();
        std::mem::take(&mut self.cur)
    }

    /// End the block being gathered. In a table cell a block is a line.
    fn flush(&mut self) {
        if self.cell {
            self.br();
            return;
        }
        let inl = self.take();
        if inl.is_empty() || self.doc.blocks.len() >= MAX_BLOCKS {
            return;
        }
        let b = match &mut self.run {
            Run::Para => Block::Para(inl),
            Run::Quote => Block::Quote(inl),
            Run::Note => Block::Note(inl),
            Run::Item(depth, marker) => Block::Item {
                depth: *depth,
                marker: std::mem::take(marker),
                text: inl,
            },
        };
        self.doc.blocks.push(b);
    }

    fn push(&mut self, b: Block) {
        if self.doc.blocks.len() < MAX_BLOCKS {
            self.doc.blocks.push(b);
        }
    }

    /// Gather the inline content of `n` alone (a heading, a caption, a cell).
    fn inline_of(&mut self, n: &Node, cell: bool) -> Vec<Inline> {
        let saved = (
            std::mem::take(&mut self.cur),
            self.cell,
            self.style,
            self.link,
        );
        self.cell = cell;
        self.children(n);
        let got = self.take();
        (self.cur, self.cell, self.style, self.link) = saved;
        got
    }

    fn children(&mut self, n: &Node) {
        for c in &n.children {
            match c {
                Child::Text(s) => self.text(s),
                Child::Node(k) => self.node(k),
            }
        }
    }

    /// Children as a block of their own kind.
    fn block(&mut self, n: &Node, run: Option<Run>) {
        self.flush();
        let saved = run.map(|r| std::mem::replace(&mut self.run, r));
        self.children(n);
        self.flush();
        if let Some(s) = saved {
            self.run = s;
        }
    }

    fn styled(&mut self, n: &Node, f: impl Fn(&mut Style)) {
        let saved = self.style;
        f(&mut self.style);
        self.children(n);
        self.style = saved;
    }

    fn img(&mut self, n: &Node) {
        let Some(src) = n.attr("src").filter(|s| !s.is_empty()) else {
            return;
        };
        let formula = classes(n).any(|c| c.starts_with("mwe-math-fallback-image"));
        if !(self.has)(src) {
            if formula {
                let saved = self.style;
                self.style.mono = true;
                let t = tex(n.attr("alt").unwrap_or(""));
                self.text(&t);
                self.style = saved;
            }
            return;
        }
        let num = |k: &str| {
            n.attr(k)
                .and_then(|v| v.trim().trim_end_matches("px").parse::<u32>().ok())
                .filter(|v| *v > 0 && *v < 20_000)
        };
        let style = n.attr("style").unwrap_or("");
        let (w, h) = if formula {
            (
                style_len(style, "width", "ex").unwrap_or(400),
                style_len(style, "height", "ex").unwrap_or(250),
            )
        } else {
            match (num("width"), num("height")) {
                (Some(w), Some(h)) => (w, h),
                _ => return,
            }
        };
        self.cur.push(Inline::Image {
            src: src.to_string(),
            w,
            h,
            formula,
        });
    }

    /// A picture with its caption (`<figure>`, or the older `div.thumb`).
    fn figure(&mut self, n: &Node) {
        self.flush();
        let cap = find(n, "figcaption").or_else(|| find_class(n, "thumbcaption"));
        let caption = cap.map(|c| self.inline_of(c, true)).unwrap_or_default();
        let num = |img: &Node, k: &str| {
            img.attr(k)
                .and_then(|v| v.trim().parse::<u32>().ok())
                .filter(|v| *v > 0 && *v < 20_000)
        };
        let pic = find(n, "img").and_then(|img| {
            Some((
                img.attr("src").filter(|s| (self.has)(s))?.to_string(),
                num(img, "width")?,
                num(img, "height")?,
            ))
        });
        let Some((src, w, h)) = pic else {
            // No picture to show. A linked one (the tiles of a main page) leaves its caption
            // as an entry of a list; any other leaves nothing.
            if self.link.is_some() && !caption.is_empty() && !self.cell {
                self.push(Block::Item {
                    depth: 0,
                    marker: "\u{2022}".into(),
                    text: caption,
                });
            }
            return;
        };
        if self.cell {
            self.br();
            self.cur.push(Inline::Image {
                src: src.clone(),
                w,
                h,
                formula: false,
            });
            self.br();
            self.cur.extend(caption);
            self.br();
        } else {
            self.push(Block::Figure { src, w, h, caption });
        }
    }

    fn list(&mut self, n: &Node, ordered: bool) {
        if self.cell {
            // In a cell (an infobox value) a list is its items, one to a line.
            for li in n.nodes().filter(|k| k.name == "li" && !hidden(k)) {
                self.br();
                self.children(li);
            }
            self.br();
            return;
        }
        self.flush();
        let saved = self.run.clone();
        self.depth = self.depth.saturating_add(1);
        let depth = self.depth - 1;
        let mut count = n
            .attr("start")
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(1);
        for li in n.nodes() {
            if hidden(li) {
                continue;
            }
            if li.name != "li" {
                self.node(li);
                continue;
            }
            if let Some(v) = li.attr("value").and_then(|s| s.trim().parse::<i64>().ok()) {
                count = v;
            }
            let marker = if ordered {
                format!("{count}.")
            } else if depth == 0 {
                "\u{2022}".to_string()
            } else {
                "\u{2013}".to_string()
            };
            count += 1;
            self.run = Run::Item(depth, marker);
            self.children(li);
            self.flush();
        }
        self.depth -= 1;
        self.run = saved;
    }

    fn table(&mut self, n: &Node) {
        if self.cell {
            // A table in a cell: its cells as lines of text.
            for tr in rows(n) {
                self.br();
                let mut first = true;
                for c in tr
                    .nodes()
                    .filter(|c| (c.name == "td" || c.name == "th") && !hidden(c))
                {
                    if !first && !self.ends_open() {
                        self.text(" \u{b7} ");
                    }
                    first = false;
                    self.children(c);
                }
            }
            self.br();
            return;
        }
        self.flush();
        let mut t = Table {
            facts: classes(n).any(|c| c.starts_with("infobox")),
            ..Default::default()
        };
        if let Some(c) = n.nodes().find(|c| c.name == "caption" && !hidden(c)) {
            t.caption = self.inline_of(c, true);
        }
        for tr in rows(n) {
            let mut row = Vec::new();
            for c in tr
                .nodes()
                .filter(|c| (c.name == "td" || c.name == "th") && !hidden(c))
            {
                let span = |k: &str| {
                    c.attr(k)
                        .and_then(|v| v.trim().parse::<u32>().ok())
                        .unwrap_or(1)
                        .clamp(1, 60) as u8
                };
                let saved = self.style;
                self.style = Style::default();
                let text = self.inline_of(c, true);
                self.style = saved;
                row.push(Cell {
                    text,
                    head: c.name == "th",
                    cols: span("colspan"),
                    rows: span("rowspan"),
                });
            }
            if row.iter().any(|c| !c.text.is_empty()) {
                t.rows.push(row);
            }
        }
        match t.columns() {
            0 => {}
            // One column is a frame around something, not a table: its cells as paragraphs.
            1 => {
                if !t.caption.is_empty() {
                    self.push(Block::Note(t.caption));
                }
                for c in t.rows.into_iter().flatten() {
                    for line in c
                        .text
                        .split(|i| *i == Inline::Break)
                        .filter(|l| !l.is_empty())
                    {
                        self.push(Block::Para(line.to_vec()));
                    }
                }
            }
            _ => self.push(Block::Table(t)),
        }
    }

    fn node(&mut self, n: &Node) {
        if hidden(n) {
            return;
        }
        if n.name == "span"
            && n.attr("style")
                .is_some_and(|s| s.replace(' ', "").contains("display:inline-block"))
        {
            self.stacked += 1;
            self.children(n);
            self.stacked -= 1;
            return;
        }
        match n.name.as_str() {
            "br" if self.stacked > 0 => {}
            "br" => self.br(),
            "wbr" => {}
            "hr" => {
                self.flush();
                if !self.cell {
                    self.push(Block::Rule);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                let level = n.name.as_bytes()[1] - b'0';
                let text = self.inline_of(n, true);
                let text: Vec<Inline> = text
                    .into_iter()
                    .filter(|i| matches!(i, Inline::Text { .. }))
                    .collect();
                if text.is_empty() {
                    return;
                }
                if self.cell {
                    self.br();
                    self.styled_inl(text);
                    self.br();
                } else if level == 1 && self.doc.title.is_empty() {
                    self.doc.title = plain(&text);
                    self.push(Block::Heading { level, text });
                } else {
                    self.push(Block::Heading {
                        level: level.max(2),
                        text,
                    });
                }
            }
            "p" => self.block(n, None),
            "blockquote" => self.block(n, Some(Run::Quote)),
            "ul" | "ol" | "menu" => self.list(n, n.name == "ol"),
            "dl" => self.block(n, None),
            "dt" => {
                self.flush();
                self.styled(n, |s| s.bold = true);
                self.flush();
            }
            "dd" => {
                let depth = self.depth;
                self.block(n, Some(Run::Item(depth, String::new())));
            }
            "pre" => {
                self.flush();
                let saved = (std::mem::take(&mut self.cur), self.pre);
                self.pre = true;
                self.children(n);
                let text = plain_pre(&std::mem::take(&mut self.cur));
                (self.cur, self.pre) = saved;
                if self.cell {
                    self.text(&text);
                } else if !text.trim().is_empty() {
                    self.push(Block::Pre(text.trim_end().to_string()));
                }
            }
            "table" => self.table(n),
            "figure" => self.figure(n),
            "img" => self.img(n),
            "a" => self.anchor(n),
            "b" | "strong" => self.styled(n, |s| s.bold = true),
            "i" | "em" | "cite" | "var" | "dfn" => self.styled(n, |s| s.italic = true),
            "code" | "tt" | "kbd" | "samp" => self.styled(n, |s| s.mono = true),
            "sup" => self.styled(n, |s| s.shift = 1),
            "sub" => self.styled(n, |s| s.shift = -1),
            "q" => {
                self.text("\u{201c}");
                self.children(n);
                self.text("\u{201d}");
            }
            "div" | "section" | "article" | "main" | "center" | "details" | "summary"
            | "header" | "footer" | "aside" | "address" | "figcaption" | "body" | "html"
            | "caption" => {
                if n.name == "div"
                    && (has_class(n, "thumb") || has_class(n, "thumbinner"))
                    && find(n, "img").is_some()
                    && find_class(n, "thumbcaption").is_some()
                {
                    self.figure(n);
                } else if classes(n).any(|c| matches!(c, "hatnote" | "dablink" | "rellink"))
                    || n.attr("style").is_some_and(|s| s.contains("dashed"))
                {
                    // (The dashed frame is the line about the source and the licence that
                    // closes every page.)
                    self.block(n, Some(Run::Note));
                } else {
                    let inline = n
                        .attr("style")
                        .is_some_and(|s| s.replace(' ', "").contains("display:inline"));
                    if inline {
                        self.children(n);
                    } else {
                        self.block(n, None);
                    }
                }
            }
            _ => self.children(n),
        }
    }

    fn styled_inl(&mut self, inl: Vec<Inline>) {
        for i in inl {
            if let Inline::Text {
                text,
                mut style,
                link,
            } = i
            {
                style.bold = true;
                self.cur.push(Inline::Text { text, style, link });
            }
        }
    }

    fn anchor(&mut self, n: &Node) {
        let href = n.attr("href").unwrap_or("");
        let inner = !href.is_empty()
            && !has_class(n, "new")
            && !has_class(n, "external")
            && matches!(crate::doc::target("x", href), Target::Page(..));
        if !inner || self.link.is_some() {
            self.children(n);
            return;
        }
        let next = self.doc.links.len() as u32;
        let id = *self.link_ids.entry(href.to_string()).or_insert(next);
        if id == next {
            self.doc.links.push(href.to_string());
        }
        self.link = Some(id);
        self.children(n);
        self.link = None;
    }
}

fn rows(table: &Node) -> Vec<&Node> {
    let mut out = Vec::new();
    for c in table.nodes() {
        match c.name.as_str() {
            "tr" if !hidden(c) => out.push(c),
            "thead" | "tbody" | "tfoot" => {
                out.extend(c.nodes().filter(|r| r.name == "tr" && !hidden(r)))
            }
            _ => {}
        }
    }
    out
}

fn plain_pre(inl: &[Inline]) -> String {
    inl.iter()
        .map(|i| match i {
            Inline::Text { text, .. } => text.as_str(),
            Inline::Break => "\n",
            Inline::Image { .. } => "",
        })
        .collect()
}

/// A heading with nothing under it (its references or its navigation box went) goes too.
fn drop_empty_sections(blocks: &mut Vec<Block>) {
    let mut keep = vec![true; blocks.len()];
    // From the end: a heading is empty when what follows is the end or a heading that is not
    // one of its own parts (a part that was kept keeps its parent).
    let mut next: Option<u8> = Some(0);
    for i in (0..blocks.len()).rev() {
        match &blocks[i] {
            Block::Heading { level, .. } if *level > 1 => {
                if next.is_some_and(|n| n <= *level) {
                    keep[i] = false;
                } else {
                    next = Some(*level);
                }
            }
            _ => next = None,
        }
    }
    let mut k = keep.iter();
    blocks.retain(|_| *k.next().unwrap());
}

/// The article in `html`. `fallback_title` is used when the page has no `<h1>`; `has` says
/// whether the archive holds a picture (formulas without one are shown as TeX, other
/// pictures left out).
pub fn article(html: &str, fallback_title: &str, has: &dyn Fn(&str) -> bool) -> Doc {
    let root = tree(html);
    let mut w = Walker {
        doc: Doc::default(),
        cur: Vec::new(),
        run: Run::Para,
        style: Style::default(),
        link: None,
        link_ids: HashMap::new(),
        depth: 0,
        cell: false,
        pre: false,
        stacked: 0,
        has,
    };
    // The article is the content element when the page has one, else the body.
    let body = find(&root, "body").unwrap_or(&root);
    w.children(body);
    w.flush();
    let mut doc = w.doc;
    drop_empty_sections(&mut doc.blocks);
    if doc.title.is_empty() {
        doc.title = fallback_title.to_string();
        if !doc.title.is_empty() {
            let text = vec![Inline::Text {
                text: doc.title.clone(),
                style: Style::default(),
                link: None,
            }];
            doc.blocks.insert(0, Block::Heading { level: 1, text });
        }
    }
    doc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{plain, Block, Inline};

    fn parse(html: &str) -> Doc {
        article(html, "Fallback", &|src| src.ends_with("there.png"))
    }

    fn texts(d: &Doc) -> Vec<String> {
        d.blocks
            .iter()
            .map(|b| match b {
                Block::Heading { level, text } => format!("h{level} {}", plain(text)),
                Block::Para(t) => format!("p {}", plain(t)),
                Block::Item { depth, text, .. } => format!("li{depth} {}", plain(text)),
                Block::Quote(t) => format!("q {}", plain(t)),
                Block::Note(t) => format!("note {}", plain(t)),
                Block::Pre(t) => format!("pre {t}"),
                Block::Rule => "rule".into(),
                Block::Figure { src, caption, .. } => format!("fig {src} {}", plain(caption)),
                Block::Table(t) => format!(
                    "table {}x{}{}",
                    t.rows.len(),
                    t.columns(),
                    if t.facts { " facts" } else { "" }
                ),
            })
            .collect()
    }

    #[test]
    fn an_article_becomes_blocks() {
        let d = parse(
            r##"<html><head><title>T</title><style>p{}</style></head><body>
            <h1>Tide</h1><div class="hatnote">For other uses, see <a href="Tide_(x)">Tide (x)</a>.</div>
            <p>The <b>tide</b> rises<sup class="reference"><a href="#cite_note-1">[1]</a></sup> and <i>falls</i>.<span style="display:none">hidden</span></p>
            <p></p>
            <h2 id="Kinds">Kinds<span class="mw-editsection">[edit]</span></h2>
            <ul><li>Spring<ul><li>at new moon</li></ul></li><li>Neap</li></ul>
            <blockquote><p>Time and tide.</p></blockquote>
            <pre>HW 04:12
LW 10:31</pre>
            <figure><img src="there.png" width="300" height="200"><figcaption>A beach</figcaption></figure>
            <figure><img src="gone.png" width="300" height="200"><figcaption>Not in the file</figcaption></figure>
            <h2>Empty section</h2>
            <h2>References</h2><ol class="references"><li>A book.</li></ol>
            <div class="navbox"><a href="X">X</a></div><script>var a = "<p>no</p>";</script>
            </body></html>"##,
        );
        assert_eq!(d.title, "Tide");
        assert_eq!(
            texts(&d),
            [
                "h1 Tide",
                "note For other uses, see Tide (x).",
                "p The tide rises and falls.",
                "h2 Kinds",
                "li0 Spring",
                "li1 at new moon",
                "li0 Neap",
                "q Time and tide.",
                "pre HW 04:12\nLW 10:31",
                "fig there.png A beach",
            ]
        );
        assert_eq!(d.sections(), [(2, "Kinds".to_string(), 3)]);
        // Bold and italic are kept; the link is numbered.
        let Block::Para(p) = &d.blocks[2] else {
            panic!()
        };
        assert!(p.iter().any(
            |i| matches!(i, Inline::Text { text, style, .. } if text == "tide" && style.bold)
        ));
        assert!(p.iter().any(
            |i| matches!(i, Inline::Text { text, style, .. } if text == "falls" && style.italic)
        ));
        assert_eq!(d.links, ["Tide_(x)"]);
    }

    #[test]
    fn tables_are_kept_as_tables() {
        let d = parse(
            r#"<h1>X</h1><table class="infobox"><tr><th colspan="2">Skerry</th></tr><tr><th>Built</th><td>1861</td></tr><tr><th>Height</th><td>34 m</td></tr></table>
            <table class="wikitable"><caption>Lights</caption><tr><th>Light</th><th>Built</th><th>Height</th></tr><tr><td>A</td><td>1838</td><td rowspan="2">19 m</td></tr><tr><td>B</td><td>1904</td></tr></table>
            <table><tr><td><p>Only a frame around text.</p></td></tr></table>"#,
        );
        assert_eq!(
            texts(&d),
            [
                "h1 X",
                "table 3x2 facts",
                "table 3x3",
                "p Only a frame around text."
            ]
        );
        let Block::Table(t) = &d.blocks[2] else {
            panic!()
        };
        assert_eq!(plain(&t.caption), "Lights");
        assert!(t.rows[0].iter().all(|c| c.head));
        assert_eq!(t.rows[1][2].rows, 2);
    }

    #[test]
    fn links_out_of_the_wiki_are_plain_text() {
        let d = parse(
            r##"<h1>X</h1><p><a href="Tide#Kinds">in</a> <a href="https://example.org/">out</a> <a href="#top">here</a> <a class="new" href="Missing">red</a></p>"##,
        );
        let Block::Para(p) = &d.blocks[1] else {
            panic!()
        };
        let linked: Vec<&str> = p
            .iter()
            .filter_map(|i| {
                if let Inline::Text {
                    text,
                    link: Some(_),
                    ..
                } = i
                {
                    Some(text.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert!(
            linked.contains(&"in") && !linked.contains(&"out"),
            "{linked:?}"
        );
        assert_eq!(plain(p), "in out here red");
    }

    #[test]
    fn formulas_and_stacked_indices() {
        // A chemical formula stacks an empty superscript over the subscript with a line
        // break between them: that is not a break of the line.
        let d = parse(
            r#"<h1>X</h1><p>SF<span style="display:inline-block;line-height:1em"><sup></sup><br><sub>6</sub></span> and E = mc<sup>2</sup><br>next</p>"#,
        );
        let Block::Para(p) = &d.blocks[1] else {
            panic!()
        };
        assert_eq!(p.iter().filter(|i| **i == Inline::Break).count(), 1);
        assert!(p.iter().any(
            |i| matches!(i, Inline::Text { text, style, .. } if text == "6" && style.shift == -1)
        ));
        assert!(p.iter().any(
            |i| matches!(i, Inline::Text { text, style, .. } if text == "2" && style.shift == 1)
        ));
        // A formula whose picture is not in the file is shown as its source.
        let d = parse(
            r#"<h1>X</h1><p>Then <span class="mwe-math-element"><img src="gone.svg" class="mwe-math-fallback-image-inline" alt="{\displaystyle a^{2}}"></span> holds.</p>"#,
        );
        assert!(plain(match &d.blocks[1] {
            Block::Para(p) => p,
            _ => panic!(),
        })
        .contains("a^{2}"));
    }

    #[test]
    fn a_page_without_a_heading_takes_the_title_of_its_entry() {
        assert_eq!(parse("<p>Just text.</p>").title, "Fallback");
        assert!(parse("")
            .blocks
            .iter()
            .all(|b| matches!(b, Block::Heading { .. })));
        // Unclosed and misnested markup does not lose text.
        let d = parse("<h1>X</h1><p>one<p>two <b>three</p><ul><li>four<li>five</ul>");
        assert_eq!(
            texts(&d),
            ["h1 X", "p one", "p two three", "li0 four", "li0 five"]
        );
    }
}
