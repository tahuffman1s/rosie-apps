//! HTML to things an e-ink screen can show: plain text, and blocks of text (paragraphs,
//! headings, quotes, list items, preformatted lines) for the article view. Also the
//! "readable part" of a whole web page.

use crate::markup::{self, attr, escape, Token};
use crate::text::squash;

/// One block of an article. Text is plain, whitespace collapsed (except `Pre`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading(String),
    Para(String),
    Quote(String),
    /// A list item with its marker ("• " or "3. ") already in the text.
    Item(String),
    /// One line of preformatted text.
    Pre(String),
    Rule,
}

impl Block {
    /// The text of the block ("" for a rule).
    pub fn text(&self) -> &str {
        match self {
            Block::Heading(s)
            | Block::Para(s)
            | Block::Quote(s)
            | Block::Item(s)
            | Block::Pre(s) => s,
            Block::Rule => "",
        }
    }
}

/// Most blocks kept from one document.
const MAX_BLOCKS: usize = 4000;
/// Deepest element nesting tracked; deeper elements are treated as inline.
const MAX_DEPTH: usize = 200;

/// Elements whose content is never article text.
const SKIP: [&str; 16] = [
    "head", "script", "style", "noscript", "template", "svg", "math", "iframe", "object", "select",
    "button", "form", "nav", "dialog", "canvas", "audio",
];
/// Elements that are page furniture when looking for the article in a whole page.
const FURNITURE: [&str; 4] = ["header", "footer", "aside", "menu"];
/// Words in `class` or `id` that mark page furniture.
const FURNITURE_WORDS: [&str; 22] = [
    "comment",
    "sidebar",
    "share",
    "social",
    "related",
    "promo",
    "advert",
    "cookie",
    "banner",
    "newsletter",
    "subscribe",
    "breadcrumb",
    "pagination",
    "footer",
    "navbar",
    "menu",
    "popup",
    "modal",
    "widget",
    "toolbar",
    "masthead",
    "byline-",
];
/// Elements that end the current run of inline text.
const BLOCKS: [&str; 30] = [
    "p",
    "div",
    "section",
    "article",
    "main",
    "body",
    "html",
    "ul",
    "ol",
    "dl",
    "dt",
    "dd",
    "table",
    "tr",
    "thead",
    "tbody",
    "figure",
    "figcaption",
    "address",
    "details",
    "summary",
    "header",
    "footer",
    "aside",
    "center",
    "fieldset",
    "hgroup",
    "caption",
    "tfoot",
    "menu",
];
/// Elements that do not separate words.
const INLINE: [&str; 22] = [
    "a", "b", "i", "em", "strong", "span", "code", "sup", "sub", "u", "s", "small", "mark", "abbr",
    "cite", "q", "font", "kbd", "var", "time", "wbr", "tt",
];
/// Elements whose blocks are scored as one container when looking for the article.
const CONTAINERS: [&str; 6] = ["article", "main", "div", "section", "td", "body"];

struct Open {
    name: String,
    /// Container id (index into `Walker::containers`) when this element is one.
    container: Option<usize>,
    skip: bool,
    quote: bool,
    list: Option<ListKind>,
    pre: bool,
    item: bool,
}

#[derive(Clone, Copy)]
enum ListKind {
    Bullets,
    Numbers(u32),
}

struct Container {
    name: String,
    parent: Option<usize>,
}

/// A block with the containers it sits in (innermost last).
struct Placed {
    block: Block,
    container: Option<usize>,
}

struct Walker {
    stack: Vec<Open>,
    containers: Vec<Container>,
    out: Vec<Placed>,
    buf: String,
    /// Marker for the list item being collected ("• ", "2. ").
    marker: Option<String>,
    heading: bool,
    /// Treat header/footer/aside and furniture-named elements as skipped.
    page: bool,
}

impl Walker {
    fn skipping(&self) -> bool {
        self.stack.iter().any(|o| o.skip)
    }
    fn in_pre(&self) -> bool {
        self.stack.iter().any(|o| o.pre)
    }
    fn in_quote(&self) -> bool {
        self.stack.iter().any(|o| o.quote)
    }
    fn container(&self) -> Option<usize> {
        self.stack.iter().rev().find_map(|o| o.container)
    }

    fn push(&mut self, block: Block) {
        if self.out.len() < MAX_BLOCKS {
            let container = self.container();
            self.out.push(Placed { block, container });
        }
    }

    /// End the current run of text as a block.
    fn flush(&mut self) {
        if self.in_pre() {
            let text = std::mem::take(&mut self.buf);
            let text = text.trim_matches('\n');
            if !text.trim().is_empty() {
                for line in text.split('\n') {
                    self.push(Block::Pre(line.trim_end().replace('\t', "    ")));
                }
            }
            return;
        }
        let text = squash(&std::mem::take(&mut self.buf));
        let marker = self.marker.take();
        if text.is_empty() {
            // Keep the marker for text that follows a nested block (`<li><p>…`).
            self.marker = marker;
            return;
        }
        let block = if self.heading {
            Block::Heading(text)
        } else if let Some(m) = marker {
            Block::Item(format!("{m}{text}"))
        } else if self.in_quote() {
            Block::Quote(text)
        } else {
            Block::Para(text)
        };
        self.push(block);
    }

    fn text(&mut self, t: &str) {
        if self.skipping() {
            return;
        }
        self.buf.push_str(t);
    }

    fn is_furniture(&self, name: &str, attrs: &[(String, String)]) -> bool {
        if !self.page {
            return false;
        }
        if FURNITURE.contains(&name) {
            // A <header> inside the article holds its title: keep that one.
            return !(name == "header" && self.stack.iter().any(|o| o.name == "article"));
        }
        if attr(attrs, "aria-hidden") == Some("true") || attr(attrs, "hidden").is_some() {
            return true;
        }
        if !matches!(
            name,
            "div" | "section" | "ul" | "ol" | "p" | "span" | "table"
        ) {
            return false;
        }
        let marks = format!(
            "{} {}",
            attr(attrs, "class").unwrap_or(""),
            attr(attrs, "id").unwrap_or("")
        )
        .to_ascii_lowercase();
        marks.len() > 1 && FURNITURE_WORDS.iter().any(|w| marks.contains(w))
    }

    fn open(&mut self, name: &str, attrs: &[(String, String)], empty: bool) {
        match name {
            "br" => {
                if self.in_pre() {
                    self.buf.push('\n');
                } else if !self.skipping() {
                    self.flush();
                }
                return;
            }
            "hr" => {
                if !self.skipping() {
                    self.flush();
                    self.push(Block::Rule);
                }
                return;
            }
            "img" => {
                let alt = squash(attr(attrs, "alt").unwrap_or(""));
                if !self.skipping() && !alt.is_empty() && alt.chars().count() > 3 {
                    self.flush();
                    self.push(Block::Para(format!("[Image: {alt}]")));
                }
                return;
            }
            "td" | "th" if !self.buf.trim().is_empty() => self.buf.push_str(" \u{2502} "),
            _ => {}
        }
        if matches!(
            name,
            "input"
                | "meta"
                | "link"
                | "source"
                | "track"
                | "wbr"
                | "col"
                | "area"
                | "base"
                | "embed"
                | "param"
        ) || empty
        {
            return;
        }
        // HTML closes an open <p> or <li> when the next one starts.
        if name == "p" || name == "li" {
            if let Some(at) = self.stack.iter().rposition(|o| o.name == name) {
                let barrier = self.stack[at..]
                    .iter()
                    .skip(1)
                    .any(|o| matches!(o.name.as_str(), "ul" | "ol" | "blockquote" | "div" | "td"));
                if !barrier {
                    self.close(name);
                }
            }
        }
        let is_block = BLOCKS.contains(&name)
            || matches!(
                name,
                "li" | "blockquote" | "pre" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            );
        let skip = SKIP.contains(&name) || self.is_furniture(name, attrs);
        if is_block && !self.skipping() {
            self.flush();
        }
        if self.stack.len() >= MAX_DEPTH {
            return;
        }
        let mut o = Open {
            name: name.to_string(),
            container: None,
            skip,
            quote: name == "blockquote",
            list: None,
            pre: name == "pre",
            item: false,
        };
        match name {
            "ul" | "menu" => o.list = Some(ListKind::Bullets),
            "ol" => {
                o.list = Some(ListKind::Numbers(
                    attr(attrs, "start")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(1),
                ))
            }
            "li" => {
                o.item = true;
                let marker = match self.stack.iter_mut().rev().find_map(|o| o.list.as_mut()) {
                    Some(ListKind::Numbers(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "\u{2022} ".to_string(),
                };
                self.marker = Some(marker);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.heading = true,
            _ => {}
        }
        if CONTAINERS.contains(&name) && !skip {
            let parent = self.container();
            self.containers.push(Container {
                name: name.to_string(),
                parent,
            });
            o.container = Some(self.containers.len() - 1);
        }
        self.stack.push(o);
    }

    fn close(&mut self, name: &str) {
        let Some(at) = self.stack.iter().rposition(|o| o.name == name) else {
            return;
        };
        let is_block = BLOCKS.contains(&name)
            || matches!(
                name,
                "li" | "blockquote" | "pre" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            );
        if is_block
            || self.stack[at..]
                .iter()
                .any(|o| BLOCKS.contains(&o.name.as_str()) || o.item || o.pre)
        {
            if !self.skipping() {
                self.flush();
            } else {
                self.buf.clear();
            }
        }
        if matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
            self.heading = false;
        }
        if self.stack[at..].iter().any(|o| o.item) {
            self.marker = None;
        }
        self.stack.truncate(at);
    }
}

fn walk(html: &str, page: bool) -> (Vec<Placed>, Vec<Container>) {
    let mut w = Walker {
        stack: Vec::new(),
        containers: Vec::new(),
        out: Vec::new(),
        buf: String::new(),
        marker: None,
        heading: false,
        page,
    };
    for t in markup::html(html) {
        match t {
            Token::Open { name, attrs, empty } => w.open(&name, &attrs, empty),
            Token::Close { name } => w.close(&name),
            Token::Text(t) | Token::CData(t) => w.text(&t),
        }
    }
    w.flush();
    (w.out, w.containers)
}

fn tidy(mut blocks: Vec<Block>) -> Vec<Block> {
    // No rule first, last or doubled.
    blocks.dedup_by(|a, b| *a == Block::Rule && *b == Block::Rule);
    while blocks.first() == Some(&Block::Rule) {
        blocks.remove(0);
    }
    while blocks.last() == Some(&Block::Rule) {
        blocks.pop();
    }
    blocks
}

/// The blocks of an HTML fragment (an article body from a feed). Text without any markup
/// becomes paragraphs at blank lines.
pub fn to_blocks(html: &str) -> Vec<Block> {
    if !html.contains('<') {
        return html
            .split("\n\n")
            .map(|p| squash(&markup::decode_entities(p)))
            .filter(|p| !p.is_empty())
            .map(Block::Para)
            .collect();
    }
    tidy(walk(html, false).0.into_iter().map(|p| p.block).collect())
}

/// All text of an HTML fragment on one line.
pub fn to_text(html: &str) -> String {
    let mut out = String::new();
    for t in markup::html(html) {
        match t {
            Token::Text(t) | Token::CData(t) => out.push_str(&t),
            Token::Open { name, .. } | Token::Close { name } => {
                if !INLINE.contains(&name.as_str()) {
                    out.push(' ');
                }
            }
        }
    }
    squash(&out)
}

/// Blocks back to simple HTML (what the article store keeps, and what goes to the reader).
pub fn blocks_to_html(blocks: &[Block]) -> String {
    let mut out = String::new();
    let mut in_pre = false;
    for b in blocks {
        if in_pre && !matches!(b, Block::Pre(_)) {
            out.push_str("</pre>\n");
            in_pre = false;
        }
        match b {
            Block::Heading(t) => out.push_str(&format!("<h2>{}</h2>\n", escape(t))),
            Block::Para(t) => out.push_str(&format!("<p>{}</p>\n", escape(t))),
            Block::Quote(t) => {
                out.push_str(&format!("<blockquote><p>{}</p></blockquote>\n", escape(t)))
            }
            // The marker is part of the text, so a plain paragraph keeps it as it is.
            Block::Item(t) => out.push_str(&format!("<p>{}</p>\n", escape(t))),
            Block::Pre(t) => {
                if !in_pre {
                    out.push_str("<pre>");
                    in_pre = true;
                }
                out.push_str(&escape(t));
                out.push('\n');
            }
            Block::Rule => out.push_str("<hr>\n"),
        }
    }
    if in_pre {
        out.push_str("</pre>\n");
    }
    out
}

/// Fewest characters of text for a page's readable part to count as an article.
const MIN_ARTICLE_CHARS: usize = 250;

/// The readable part of a whole web page: the blocks of its `<article>` (the one with the
/// most text), else of `<main>`, else of the element whose own paragraphs hold the most
/// text. Navigation, headers, footers, forms and the like are left out. Empty when the
/// page has no text worth reading (a script-only page, a login wall).
pub fn extract_article(html: &str) -> Vec<Block> {
    let (placed, containers) = walk(html, true);
    if placed.is_empty() {
        return Vec::new();
    }
    // Text directly in each container, and text anywhere below it.
    let mut own = vec![0usize; containers.len()];
    let mut total = vec![0usize; containers.len()];
    for p in &placed {
        let weight = match &p.block {
            Block::Para(t) | Block::Quote(t) => t.chars().count(),
            Block::Item(t) | Block::Pre(t) => t.chars().count() / 2,
            Block::Heading(_) | Block::Rule => 0,
        };
        let mut c = p.container;
        if let Some(i) = c {
            own[i] += weight;
        }
        while let Some(i) = c {
            total[i] += weight;
            c = containers[i].parent;
        }
    }
    let best_named = |name: &str| {
        (0..containers.len())
            .filter(|&i| containers[i].name == name)
            .max_by_key(|&i| total[i])
            .filter(|&i| total[i] >= MIN_ARTICLE_CHARS)
    };
    let chosen = best_named("article")
        .or_else(|| best_named("main"))
        .or_else(|| {
            // The container with the most text of its own; widen to its parent while that holds
            // more than twice as much (an article split over several sibling elements).
            let mut i = (0..containers.len()).max_by_key(|&i| own[i])?;
            let mut held = own[i];
            while let Some(p) = containers[i].parent {
                if held * 2 >= total[p] {
                    break;
                }
                i = p;
                held = total[p];
            }
            Some(i)
        });
    let inside = |mut c: Option<usize>, want: usize| -> bool {
        while let Some(i) = c {
            if i == want {
                return true;
            }
            c = containers[i].parent;
        }
        false
    };
    let blocks: Vec<Block> = match chosen {
        Some(want) => placed
            .into_iter()
            .filter(|p| inside(p.container, want))
            .map(|p| p.block)
            .collect(),
        None => placed.into_iter().map(|p| p.block).collect(),
    };
    let chars: usize = blocks.iter().map(|b| b.text().chars().count()).sum();
    if chars < MIN_ARTICLE_CHARS {
        return Vec::new();
    }
    tidy(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Block {
        Block::Para(s.into())
    }

    #[test]
    fn paragraphs_headings_and_breaks() {
        let b = to_blocks("<h1>Title</h1><p>One <b>bold</b>\n and <a href='x'>link</a>.</p>Loose text<br>next line<p>Unclosed<p>Second");
        assert_eq!(
            b,
            vec![
                Block::Heading("Title".into()),
                p("One bold and link."),
                p("Loose text"),
                p("next line"),
                p("Unclosed"),
                p("Second")
            ]
        );
    }

    #[test]
    fn lists_quotes_pre_and_rules() {
        let b = to_blocks(
            "<ul><li>a<li>b</li></ul><ol start=3><li><p>c</p></li><li>d</li></ol><blockquote><p>q1</p><p>q2</p></blockquote>\
             <hr><pre><code>fn x() {\n\tlet a = 1;\n}\n</code></pre><hr><hr>",
        );
        assert_eq!(
            b,
            vec![
                Block::Item("• a".into()),
                Block::Item("• b".into()),
                Block::Item("3. c".into()),
                Block::Item("4. d".into()),
                Block::Quote("q1".into()),
                Block::Quote("q2".into()),
                Block::Rule,
                Block::Pre("fn x() {".into()),
                Block::Pre("    let a = 1;".into()),
                Block::Pre("}".into()),
            ]
        );
    }

    #[test]
    fn images_tables_and_skipped_elements() {
        let b = to_blocks(
            "<p>Before</p><img src=a.png alt='A chart of sales'><img src=b.png alt=''><script>var x = '<p>no</p>';</script>\
             <table><tr><th>Name</th><th>Size</th></tr><tr><td>a</td><td>1</td></tr></table><form><p>Email</p></form><style>p{}</style>",
        );
        assert_eq!(
            b,
            vec![
                p("Before"),
                p("[Image: A chart of sales]"),
                p("Name │ Size"),
                p("a │ 1")
            ]
        );
    }

    #[test]
    fn plain_text_and_entities() {
        assert_eq!(
            to_blocks("One &amp; two\n\nThree"),
            vec![p("One & two"), p("Three")]
        );
        assert_eq!(to_blocks(""), vec![]);
        assert_eq!(
            to_text("<p>Hello&nbsp;<b>world</b></p><p>again &lt;3</p>"),
            "Hello world again <3"
        );
        assert_eq!(to_text("Tom &amp; Jerry"), "Tom & Jerry");
    }

    #[test]
    fn nested_lists_number_separately() {
        let b = to_blocks("<ol><li>one<ul><li>inner</li></ul></li><li>two</li></ol>");
        assert_eq!(
            b,
            vec![
                Block::Item("1. one".into()),
                Block::Item("• inner".into()),
                Block::Item("2. two".into())
            ]
        );
    }

    #[test]
    fn round_trip_through_html() {
        let blocks = vec![
            Block::Heading("H & co".into()),
            p("Para <1>"),
            Block::Quote("Said".into()),
            Block::Item("• x".into()),
            Block::Pre("a  b".into()),
            Block::Pre("  c".into()),
            Block::Rule,
            p("End"),
        ];
        let html = blocks_to_html(&blocks);
        let back = to_blocks(&html);
        let mut want = blocks.clone();
        want[3] = p("• x");
        assert_eq!(back, want);
    }

    fn long(s: &str) -> String {
        format!("{s} {}", "word ".repeat(80))
    }

    #[test]
    fn article_element_wins_over_page_furniture() {
        let html = format!(
            "<html><head><title>T</title></head><body><nav><p>{}</p></nav><header><p>Site header</p></header>\
             <div class='sidebar'><p>{}</p></div>\
             <article><header><h1>Real title</h1></header><p>{}</p><div class='share-buttons'><p>Share this</p></div><p>{}</p></article>\
             <footer><p>{}</p></footer></body></html>",
            long("nav"),
            long("side"),
            long("first"),
            long("second"),
            long("foot")
        );
        let b = extract_article(&html);
        assert_eq!(b.len(), 3, "{b:?}");
        assert_eq!(b[0], Block::Heading("Real title".into()));
        assert!(b[1].text().starts_with("first") && b[2].text().starts_with("second"));
    }

    #[test]
    fn densest_container_is_used_without_article_or_main() {
        let html = format!(
            "<body><div id='top'><p>Short teaser</p></div><div id='wrap'><div class='post'><h2>Post</h2><p>{}</p><p>{}</p><ul><li>point</li></ul></div>\
             <div class='related-posts'><p>{}</p></div></div></body>",
            long("alpha"),
            long("beta"),
            long("other")
        );
        let b = extract_article(&html);
        assert_eq!(b.len(), 4, "{b:?}");
        assert_eq!(b[0], Block::Heading("Post".into()));
        assert!(b[1].text().starts_with("alpha"));
        assert_eq!(b[3], Block::Item("• point".into()));
    }

    #[test]
    fn pages_without_text_give_nothing() {
        assert!(extract_article(
            "<html><body><div id='app'></div><script>boot()</script></body></html>"
        )
        .is_empty());
        assert!(extract_article("<body><p>Please sign in.</p></body>").is_empty());
        assert!(extract_article("").is_empty());
    }

    #[test]
    fn hostile_nesting_does_not_blow_up() {
        let deep = format!(
            "{}text{}",
            "<div><blockquote><ul><li>".repeat(3000),
            "</li></ul></blockquote></div>".repeat(10)
        );
        let _ = to_blocks(&deep);
        let _ = extract_article(&deep);
        let many = "<p>x</p>".repeat(MAX_BLOCKS + 50);
        assert_eq!(to_blocks(&many).len(), MAX_BLOCKS);
    }
}
