//! An article as the page view sets it: blocks of text whose words carry a style and,
//! where they are a link, the number of its target.

/// How a run of text differs from the text around it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    /// 1: superscript, -1: subscript.
    pub shift: i8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    /// `link` is an index into [`Doc::links`].
    Text {
        text: String,
        style: Style,
        link: Option<u32>,
    },
    /// A picture in the line: a formula or a small sign. `w` and `h` are pixels of the page it
    /// was made for, or, for a formula, hundredths of the x-height of the text around it.
    Image {
        src: String,
        w: u32,
        h: u32,
        formula: bool,
    },
    Break,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub text: Vec<Inline>,
    pub head: bool,
    /// Columns and rows the cell covers (at least 1).
    pub cols: u8,
    pub rows: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub caption: Vec<Inline>,
    pub rows: Vec<Vec<Cell>>,
    /// An infobox: a column of names beside a column of values.
    pub facts: bool,
}

impl Table {
    /// The number of columns of the widest row.
    pub fn columns(&self) -> usize {
        self.rows
            .iter()
            .map(|r| r.iter().map(|c| c.cols.max(1) as usize).sum())
            .max()
            .unwrap_or(0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Level 1 is the title of the page.
    Heading {
        level: u8,
        text: Vec<Inline>,
    },
    Para(Vec<Inline>),
    /// A list item; `marker` is "•", "3." or nothing (a continuation or an indented line).
    Item {
        depth: u8,
        marker: String,
        text: Vec<Inline>,
    },
    Quote(Vec<Inline>),
    Pre(String),
    Rule,
    /// A picture with its caption; `w` and `h` as the page gives them.
    Figure {
        src: String,
        w: u32,
        h: u32,
        caption: Vec<Inline>,
    },
    Table(Table),
    /// A note about the page ("For other uses, see ..."), set smaller.
    Note(Vec<Inline>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub title: String,
    pub blocks: Vec<Block>,
    /// Targets of the links, as written in the page (relative to it).
    pub links: Vec<String>,
}

/// The plain text of a run of inlines.
pub fn plain(inl: &[Inline]) -> String {
    let mut s = String::new();
    for i in inl {
        match i {
            Inline::Text { text, .. } => s.push_str(text),
            Inline::Break => s.push(' '),
            Inline::Image { .. } => {}
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Doc {
    /// The headings below the title: (level, text, index of the block).
    pub fn sections(&self) -> Vec<(u8, String, usize)> {
        self.blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| match b {
                Block::Heading { level, text } if *level > 1 => Some((*level, plain(text), i)),
                _ => None,
            })
            .collect()
    }
}

/// Where a link leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Another entry of the archive, by content path, and a place in it ("" for the top).
    Page(String, String),
    /// A place in the page itself.
    Here(String),
    /// Somewhere on the web.
    Outside,
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (
            b[i],
            b.get(i + 1).copied().and_then(hex),
            b.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, _, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Resolve `href`, as written in the page at content path `base`, to its target. Pages link
/// to each other with relative addresses (`Paris`, `../A/Paris`, `./Paris#History`).
pub fn target(base: &str, href: &str) -> Target {
    let href = href.trim();
    let (addr, frag) = href.split_once('#').unwrap_or((href, ""));
    let frag = percent_decode(frag);
    if addr.is_empty() {
        return Target::Here(frag);
    }
    // Only the schemes of the web: a title may hold a colon itself ("Star Trek: Voyager").
    const SCHEMES: [&str; 14] = [
        "http",
        "https",
        "ftp",
        "mailto",
        "geo",
        "tel",
        "irc",
        "ircs",
        "news",
        "magnet",
        "data",
        "javascript",
        "file",
        "urn",
    ];
    let scheme = addr.split_once(':').map_or("", |(s, _)| s);
    if addr.starts_with("//") || SCHEMES.iter().any(|s| scheme.eq_ignore_ascii_case(s)) {
        return Target::Outside;
    }
    let addr = addr.split('?').next().unwrap_or("");
    let mut parts: Vec<String> = if addr.starts_with('/') {
        Vec::new()
    } else {
        base.split('/').map(String::from).collect()
    };
    parts.pop();
    for seg in addr.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(percent_decode(s)),
        }
    }
    Target::Page(parts.join("/"), frag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_resolve_against_the_page() {
        let page = |p: &str| Target::Page(p.into(), String::new());
        assert_eq!(
            target("Greta_Thunberg", "Paris_Agreement"),
            page("Paris_Agreement")
        );
        assert_eq!(
            target("A/Greta_Thunberg", "Paris_Agreement"),
            page("A/Paris_Agreement")
        );
        assert_eq!(
            target("A/Greta_Thunberg", "../I/m/photo.jpg"),
            page("I/m/photo.jpg")
        );
        assert_eq!(target("AC/DC", "../Rock_music"), page("Rock_music"));
        assert_eq!(target("A/AC/DC", "../../I/x.png"), page("I/x.png"));
        assert_eq!(
            target("Paris", "./How_Dare_You_(speech)#Reception"),
            Target::Page("How_Dare_You_(speech)".into(), "Reception".into())
        );
        assert_eq!(
            target("Paris", "100%25_renewable_energy"),
            page("100%_renewable_energy")
        );
        assert_eq!(target("Paris", "Caf%C3%A9"), page("Café"));
        assert_eq!(target("Paris", "#History"), Target::Here("History".into()));
        assert_eq!(
            target("Paris", "https://en.wikipedia.org/wiki/Paris"),
            Target::Outside
        );
        assert_eq!(
            target("Paris", "//upload.wikimedia.org/x.png"),
            Target::Outside
        );
        assert_eq!(target("Paris", "geo:48.85,2.35"), Target::Outside);
        // A colon can be part of a title.
        assert_eq!(
            target("Paris", "Star_Trek:_Voyager"),
            page("Star_Trek:_Voyager")
        );
        assert_eq!(
            target("Paris", "mailto:someone@example.org"),
            Target::Outside
        );
    }
}
