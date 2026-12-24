//! OPDS catalogs: the Atom feeds of OPDS 1.x and the JSON feeds of OPDS 2.0, read into one
//! shape. A feed is a list of entries; an entry leads to another feed (navigation) or is a
//! book with files to download (acquisition). Nothing here fails on odd input: what cannot
//! be read is left out.

use crate::text::squash;
use crate::url::Url;
use crate::xml::{self, Node, Token};

/// Entries read from one document.
pub const MAX_ENTRIES: usize = 2000;
/// Related catalog links kept per book.
const MAX_RELATED: usize = 8;
/// Longest summary kept (chars).
const MAX_SUMMARY: usize = 6000;

/// A book file format the reader opens. The order is the order of preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Format {
    Epub,
    Fb2,
    Fbz,
    Mobi,
    Azw3,
    Pdf,
    Djvu,
    Cbz,
    Cbr,
    Docx,
    Odt,
    Rtf,
    Txt,
}

impl Format {
    /// The file name ending, without the dot.
    pub fn ext(self) -> &'static str {
        match self {
            Format::Epub => "epub",
            Format::Fb2 => "fb2",
            Format::Fbz => "fb2.zip",
            Format::Mobi => "mobi",
            Format::Azw3 => "azw3",
            Format::Pdf => "pdf",
            Format::Djvu => "djvu",
            Format::Cbz => "cbz",
            Format::Cbr => "cbr",
            Format::Docx => "docx",
            Format::Odt => "odt",
            Format::Rtf => "rtf",
            Format::Txt => "txt",
        }
    }

    /// The name shown on a button.
    pub fn label(self) -> &'static str {
        match self {
            Format::Epub => "EPUB",
            Format::Fb2 => "FB2",
            Format::Fbz => "FB2 (zip)",
            Format::Mobi => "MOBI",
            Format::Azw3 => "AZW3",
            Format::Pdf => "PDF",
            Format::Djvu => "DjVu",
            Format::Cbz => "CBZ",
            Format::Cbr => "CBR",
            Format::Docx => "DOCX",
            Format::Odt => "ODT",
            Format::Rtf => "RTF",
            Format::Txt => "Text",
        }
    }

    fn from_mime(mime: &str) -> Option<Format> {
        let m = mime.split(';').next().unwrap_or("").trim();
        Some(match m {
            "application/epub+zip" | "application/epub" => Format::Epub,
            "application/x-fictionbook+xml"
            | "application/fb2+xml"
            | "text/fb2+xml"
            | "application/x-fictionbook"
            | "application/fb2" => Format::Fb2,
            "application/fb2+zip" | "application/x-zip-compressed-fb2" | "application/fb2.zip" => {
                Format::Fbz
            }
            "application/x-mobipocket-ebook" => Format::Mobi,
            "application/vnd.amazon.ebook"
            | "application/vnd.amazon.mobi8-ebook"
            | "application/x-mobi8-ebook" => Format::Azw3,
            "application/pdf" => Format::Pdf,
            "image/vnd.djvu" | "image/x-djvu" | "image/djvu" | "application/djvu" => Format::Djvu,
            "application/x-cbz" | "application/vnd.comicbook+zip" => Format::Cbz,
            "application/x-cbr" | "application/vnd.comicbook-rar" => Format::Cbr,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => {
                Format::Docx
            }
            "application/vnd.oasis.opendocument.text" => Format::Odt,
            "application/rtf" | "text/rtf" => Format::Rtf,
            "text/plain" => Format::Txt,
            _ => return None,
        })
    }

    fn from_href(href: &str) -> Option<Format> {
        let path = href
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let name = path.rsplit('/').next().unwrap_or("");
        if name.ends_with(".fb2.zip") {
            return Some(Format::Fbz);
        }
        Some(match name.rsplit_once('.')?.1 {
            "epub" => Format::Epub,
            "fb2" => Format::Fb2,
            "fbz" => Format::Fbz,
            "mobi" | "prc" => Format::Mobi,
            "azw" | "azw3" => Format::Azw3,
            "pdf" => Format::Pdf,
            "djvu" | "djv" => Format::Djvu,
            "cbz" => Format::Cbz,
            "cbr" => Format::Cbr,
            "docx" => Format::Docx,
            "odt" => Format::Odt,
            "rtf" => Format::Rtf,
            "txt" => Format::Txt,
            _ => return None,
        })
    }

    /// The format of a link, from its media type or else from the address.
    pub fn of(mime: &str, href: &str) -> Option<Format> {
        Format::from_mime(&mime.to_ascii_lowercase()).or_else(|| Format::from_href(href))
    }
}

/// A file of a book that can be downloaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub href: String,
    pub format: Format,
    /// What the catalog calls it ("EPUB3 with images"); often empty.
    pub title: String,
}

impl File {
    /// The text of the download button.
    pub fn label(&self) -> String {
        let t = self.title.trim();
        // A catalog's own name is only worth showing when it says more than the format.
        if t.is_empty()
            || t.eq_ignore_ascii_case(self.format.label())
            || t.eq_ignore_ascii_case(self.format.ext())
            || t.chars().count() > 28
        {
            self.format.label().to_string()
        } else if t
            .to_ascii_lowercase()
            .contains(&self.format.label().to_ascii_lowercase())
        {
            t.to_string()
        } else {
            format!("{} ({t})", self.format.label())
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub authors: Vec<String>,
    /// Plain text, paragraphs separated by '\n'.
    pub summary: String,
    /// Where the entry leads, when it is a shelf and not a book.
    pub nav: Option<String>,
    /// Files to download, the preferred format first.
    pub files: Vec<File>,
    /// The catalog offers this book only to buy, borrow or subscribe.
    pub locked: bool,
    pub cover: String,
    pub thumb: String,
    pub categories: Vec<String>,
    pub language: String,
    pub publisher: String,
    /// The year or date of publication as the catalog writes it, cut to the date.
    pub published: String,
    /// Other shelves the book points to: (title, address).
    pub related: Vec<(String, String)>,
}

impl Entry {
    pub fn is_book(&self) -> bool {
        self.nav.is_none()
    }

    pub fn author_line(&self) -> String {
        self.authors.join(", ")
    }

    /// The picture to show: the cover, else the thumbnail.
    pub fn picture(&self) -> &str {
        if self.thumb.is_empty() {
            &self.cover
        } else {
            &self.thumb
        }
    }
}

/// How a catalog is searched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Search {
    /// An OpenSearch description document to fetch first.
    Description(String),
    /// An address with `{searchTerms}` (or `{?query}`) in it.
    Template(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Feed {
    pub title: String,
    pub entries: Vec<Entry>,
    /// The next part of a feed that comes in parts.
    pub next: Option<String>,
    pub search: Option<Search>,
}

/// Why a document is not a catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotOpds {
    /// A web page.
    Html,
    Other,
}

/// Read a catalog document fetched from `base`.
pub fn parse(body: &str, base: &str) -> Result<Feed, NotOpds> {
    let base = Url::parse(base);
    let start = body.trim_start_matches('\u{feff}').trim_start();
    if start.starts_with('{') {
        return parse_json(start, base.as_ref()).ok_or(NotOpds::Other);
    }
    let root = xml::parse_xml(body).ok_or(NotOpds::Other)?;
    match local(&root.name) {
        "feed" => Ok(parse_atom(&root, base.as_ref())),
        "entry" => {
            let e = atom_entry(&root, base.as_ref());
            Ok(Feed {
                title: e.title.clone(),
                entries: vec![e],
                ..Feed::default()
            })
        }
        "html" => Err(NotOpds::Html),
        _ if start.len() >= 14 && start[..14].eq_ignore_ascii_case("<!doctype html") => {
            Err(NotOpds::Html)
        }
        _ => Err(NotOpds::Other),
    }
}

// ------------------------------------------------------------------ Atom (OPDS 1.x)

/// A name without its namespace prefix.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn kids<'a>(n: &'a Node, name: &'a str) -> impl Iterator<Item = &'a Node> {
    n.nodes().filter(move |c| local(&c.name) == name)
}

fn kid_text(n: &Node, name: &str) -> String {
    kids(n, name)
        .map(|c| squash(&c.text()))
        .find(|t| !t.is_empty())
        .unwrap_or_default()
}

fn join(base: Option<&Url>, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with("data:") {
        return None;
    }
    match base {
        Some(b) => b.join(href).map(|u| u.to_string()),
        None => Url::parse(href).map(|u| u.to_string()),
    }
}

fn is_atom(mime: &str) -> bool {
    mime.contains("atom+xml") || mime.contains("opds+json")
}

/// HTML (or plain text) as plain text: one line per paragraph.
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    if !s.contains('<') {
        out.push_str(&xml::decode_entities(s));
    } else {
        for t in xml::html(s) {
            match t {
                Token::Text(t) | Token::CData(t) => out.push_str(&t),
                Token::Open { name, .. } | Token::Close { name } => {
                    if matches!(
                        name.as_str(),
                        "p" | "br"
                            | "div"
                            | "li"
                            | "tr"
                            | "h1"
                            | "h2"
                            | "h3"
                            | "h4"
                            | "h5"
                            | "h6"
                            | "blockquote"
                            | "ul"
                            | "ol"
                    ) {
                        out.push('\n');
                    }
                }
            }
        }
    }
    let lines: Vec<String> = out.lines().map(squash).filter(|l| !l.is_empty()).collect();
    let text = lines.join("\n");
    if text.chars().count() > MAX_SUMMARY {
        let cut: String = text.chars().take(MAX_SUMMARY).collect();
        format!("{}\u{2026}", cut.trim_end())
    } else {
        text
    }
}

/// "2021-03-04T00:00:00Z" as "2021-03-04"; a bare year stays.
fn date_part(s: &str) -> String {
    let s = s.trim();
    let d = s.split(['T', ' ']).next().unwrap_or("");
    if d.len() >= 4 && d.as_bytes()[..4].iter().all(u8::is_ascii_digit) {
        d.to_string()
    } else {
        String::new()
    }
}

fn search_of(rel: &str, mime: &str, href: &str, base: Option<&Url>) -> Option<Search> {
    if !rel.split_whitespace().any(|r| r == "search") {
        return None;
    }
    if href.contains("{searchTerms") || href.contains("{?") || href.contains("{query") {
        // A template is not a URL yet: join what is before the first brace.
        let at = href.find('{').unwrap_or(href.len());
        let (head, tail) = href.split_at(at);
        let head = if head.is_empty() {
            base.map(|b| b.to_string())?
        } else {
            join(base, head)?
        };
        // `Url` printed a path for a bare origin; keep the template as written after it.
        return Some(Search::Template(format!("{head}{tail}")));
    }
    if mime.contains("opensearchdescription") {
        return join(base, href).map(Search::Description);
    }
    None
}

fn parse_atom(root: &Node, base: Option<&Url>) -> Feed {
    // xml:base on the root moves the base of every link.
    let moved = root.attr("xml:base").and_then(|b| match base {
        Some(u) => u.join(b),
        None => Url::parse(b),
    });
    let base = moved.as_ref().or(base);
    let mut feed = Feed {
        title: kid_text(root, "title"),
        ..Feed::default()
    };
    for l in kids(root, "link") {
        let rel = l.attr("rel").unwrap_or("").to_ascii_lowercase();
        let mime = l.attr("type").unwrap_or("").to_ascii_lowercase();
        let href = l.attr("href").unwrap_or("");
        if rel.split_whitespace().any(|r| r == "next") && feed.next.is_none() {
            feed.next = join(base, href);
        }
        match search_of(&rel, &mime, href, base) {
            // A template needs no second request: it wins over a description.
            Some(s @ Search::Template(_)) => feed.search = Some(s),
            Some(s) if feed.search.is_none() => feed.search = Some(s),
            _ => {}
        }
    }
    feed.entries = kids(root, "entry")
        .take(MAX_ENTRIES)
        .map(|e| atom_entry(e, base))
        .filter(|e| !e.title.is_empty() || e.nav.is_some() || !e.files.is_empty())
        .collect();
    feed
}

fn atom_entry(n: &Node, base: Option<&Url>) -> Entry {
    let mut e = Entry {
        id: kid_text(n, "id"),
        title: kid_text(n, "title"),
        ..Entry::default()
    };
    for a in kids(n, "author") {
        let name = kid_text(a, "name");
        let name = if name.is_empty() {
            squash(&a.text())
        } else {
            name
        };
        if !name.is_empty() && !e.authors.contains(&name) {
            e.authors.push(name);
        }
    }
    let body = kids(n, "content")
        .chain(kids(n, "summary"))
        .map(|c| plain(&c.text()))
        .find(|t| !t.is_empty());
    e.summary = body.unwrap_or_default();
    for c in kids(n, "category") {
        let t = squash(
            c.attr("label")
                .filter(|l| !l.trim().is_empty())
                .or(c.attr("term"))
                .unwrap_or(""),
        );
        if !t.is_empty() && !e.categories.contains(&t) && e.categories.len() < 12 {
            e.categories.push(t);
        }
    }
    e.language = kid_text(n, "language");
    e.publisher = kid_text(n, "publisher");
    e.published = [
        kid_text(n, "issued"),
        kid_text(n, "date"),
        kid_text(n, "published"),
    ]
    .iter()
    .map(|d| date_part(d))
    .find(|d| !d.is_empty())
    .unwrap_or_default();

    // Shelves the entry links to: (rank, title, address); the lowest rank is where it leads.
    let mut shelves: Vec<(u8, String, String)> = Vec::new();
    let mut acquisition = false;
    for l in kids(n, "link") {
        let rel = l.attr("rel").unwrap_or("").to_ascii_lowercase();
        let mime = l.attr("type").unwrap_or("").to_ascii_lowercase();
        let Some(href) = join(base, l.attr("href").unwrap_or("")) else {
            continue;
        };
        let title = squash(l.attr("title").unwrap_or(""));
        if rel.contains("thumbnail") {
            if e.thumb.is_empty() {
                e.thumb = href;
            }
        } else if rel.starts_with("http://opds-spec.org/image")
            || rel.starts_with("http://opds-spec.org/cover")
            || rel == "x-stanza-cover-image"
        {
            if e.cover.is_empty() {
                e.cover = href;
            }
        } else if let Some(kind) = rel.strip_prefix("http://opds-spec.org/acquisition") {
            acquisition = true;
            let free = matches!(kind, "" | "/" | "/open-access" | "/sample");
            match Format::of(&mime, &href) {
                Some(format) if free => {
                    if !e.files.iter().any(|f| f.href == href) {
                        e.files.push(File {
                            href,
                            format,
                            title,
                        });
                    }
                }
                _ => e.locked |= !free,
            }
        } else if is_atom(&mime) && !mime.contains("type=entry") {
            let rank = match rel.as_str() {
                "subsection" | "" | "http://opds-spec.org/subsection" => 0,
                "alternate" | "collection" => 1,
                r if r.starts_with("http://opds-spec.org/sort")
                    || r.starts_with("http://opds-spec.org/") =>
                {
                    2
                }
                "related" => 3,
                "self" | "up" | "start" => continue,
                _ => 4,
            };
            shelves.push((rank, title, href));
        } else if rel == "enclosure" {
            // Plain Atom feeds of books (not OPDS proper) carry the file as an enclosure.
            if let Some(format) = Format::of(&mime, &href) {
                acquisition = true;
                e.files.push(File {
                    href,
                    format,
                    title,
                });
            }
        }
    }
    e.files.sort_by_key(|f| f.format);
    e.locked &= e.files.is_empty();
    if !acquisition {
        shelves.sort_by_key(|s| s.0);
        if !shelves.is_empty() {
            e.nav = Some(shelves.remove(0).2);
        }
    } else {
        e.related = shelves
            .into_iter()
            .filter(|s| !s.1.is_empty())
            .map(|s| (s.1, s.2))
            .take(MAX_RELATED)
            .collect();
    }
    e
}

// ------------------------------------------------------------------ JSON (OPDS 2.0)

use serde_json::Value;

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// A `rel` that is a string or a list of them.
fn rels(v: &Value) -> Vec<String> {
    match v.get("rel") {
        Some(Value::String(r)) => r.split_whitespace().map(str::to_ascii_lowercase).collect(),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_ascii_lowercase)
            .collect(),
        _ => Vec::new(),
    }
}

/// Names from a contributor value: a string, an object with `name`, or a list of either.
fn names(v: Option<&Value>, out: &mut Vec<String>) {
    match v {
        Some(Value::String(n)) => out.push(squash(n)),
        Some(Value::Object(_)) => {
            let v = v.unwrap_or(&Value::Null);
            match v.get("name") {
                Some(Value::String(n)) => out.push(squash(n)),
                // A name per language: take any.
                Some(Value::Object(m)) => {
                    out.extend(m.values().find_map(Value::as_str).map(squash))
                }
                _ => {}
            }
        }
        Some(Value::Array(a)) => a.iter().for_each(|x| names(Some(x), out)),
        _ => {}
    }
    out.retain(|n| !n.is_empty());
}

/// A title that is a string or a string per language.
fn title_of(meta: &Value) -> String {
    match meta.get("title") {
        Some(Value::String(t)) => squash(t),
        Some(Value::Object(m)) => m
            .values()
            .find_map(Value::as_str)
            .map(squash)
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn json_nav(v: &Value, base: Option<&Url>) -> Option<Entry> {
    let mime = s(v, "type").to_ascii_lowercase();
    if !mime.is_empty() && !is_atom(&mime) {
        return None;
    }
    let href = join(base, s(v, "href"))?;
    Some(Entry {
        title: squash(s(v, "title")),
        nav: Some(href),
        ..Entry::default()
    })
}

fn json_book(v: &Value, base: Option<&Url>) -> Entry {
    let meta = v.get("metadata").unwrap_or(&Value::Null);
    let mut e = Entry {
        id: s(meta, "identifier").to_string(),
        title: title_of(meta),
        summary: plain(s(meta, "description")),
        ..Entry::default()
    };
    names(meta.get("author"), &mut e.authors);
    e.language = match meta.get("language") {
        Some(Value::String(l)) => l.clone(),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    };
    let mut publisher = Vec::new();
    names(meta.get("publisher"), &mut publisher);
    e.publisher = publisher.join(", ");
    e.published = date_part(s(meta, "published"));
    let mut subjects = Vec::new();
    names(meta.get("subject"), &mut subjects);
    subjects.truncate(12);
    e.categories = subjects;
    for l in list(v, "links") {
        let Some(href) = join(base, s(l, "href")) else {
            continue;
        };
        let (mime, rel) = (s(l, "type"), rels(l));
        let acq = rel
            .iter()
            .find_map(|r| r.strip_prefix("http://opds-spec.org/acquisition"));
        // "self" is the publication's own manifest; a link without a rel to a book file is the book.
        let free = match acq {
            Some(kind) => matches!(kind, "" | "/" | "/open-access" | "/sample"),
            None => rel.is_empty() || rel.iter().any(|r| r == "enclosure"),
        };
        match Format::of(mime, &href) {
            Some(format) if free => e.files.push(File {
                href,
                format,
                title: squash(s(l, "title")),
            }),
            _ => e.locked |= acq.is_some() && !free,
        }
    }
    e.files.sort_by_key(|f| f.format);
    e.locked &= e.files.is_empty();
    // The smallest picture is enough for a page of the reader; the first is the fallback.
    let imgs = list(v, "images");
    let pick = imgs
        .iter()
        .filter(|i| {
            i.get("width")
                .and_then(Value::as_u64)
                .is_some_and(|w| (150..=800).contains(&w))
        })
        .min_by_key(|i| i.get("width").and_then(Value::as_u64));
    if let Some(href) = pick.or(imgs.first()).and_then(|i| join(base, s(i, "href"))) {
        e.cover = href;
    }
    e
}

fn json_part(v: &Value, base: Option<&Url>, out: &mut Vec<Entry>) {
    out.extend(
        list(v, "navigation")
            .iter()
            .filter_map(|n| json_nav(n, base)),
    );
    out.extend(
        list(v, "publications")
            .iter()
            .map(|p| json_book(p, base))
            .filter(|e| !e.title.is_empty()),
    );
}

fn parse_json(body: &str, base: Option<&Url>) -> Option<Feed> {
    let v: Value = serde_json::from_str(body).ok()?;
    if !v.is_object()
        || (v.get("metadata").is_none()
            && v.get("links").is_none()
            && v.get("publications").is_none()
            && v.get("navigation").is_none())
    {
        return None;
    }
    let mut feed = Feed {
        title: title_of(v.get("metadata").unwrap_or(&Value::Null)),
        ..Feed::default()
    };
    for l in list(&v, "links") {
        let rel = rels(l);
        let href = s(l, "href");
        if rel.iter().any(|r| r == "next") && feed.next.is_none() {
            feed.next = join(base, href);
        }
        if feed.search.is_none() {
            feed.search = search_of(
                &rel.join(" "),
                &s(l, "type").to_ascii_lowercase(),
                href,
                base,
            );
        }
    }
    json_part(&v, base, &mut feed.entries);
    for g in list(&v, "groups") {
        // A group with a link of its own is a shelf; else its contents are listed.
        let title = title_of(g.get("metadata").unwrap_or(&Value::Null));
        let own = list(g, "links")
            .iter()
            .find(|l| rels(l).iter().any(|r| r == "self"))
            .and_then(|l| json_nav(l, base));
        match own {
            Some(mut e) if !title.is_empty() => {
                e.title = title;
                feed.entries.push(e);
            }
            _ => json_part(g, base, &mut feed.entries),
        }
    }
    feed.entries.truncate(MAX_ENTRIES);
    Some(feed)
}

// ------------------------------------------------------------------ search

/// `s` for a URL's query: everything but letters, digits and `-._~` as `%XX`.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The address that searches for `terms`, from a template: `{searchTerms}` (OpenSearch) or
/// `{?query}` (OPDS 2.0) takes the terms, `{startPage?}` and the like sensible defaults.
pub fn search_url(template: &str, terms: &str) -> Option<String> {
    let q = percent_encode(terms.trim());
    let mut out = String::with_capacity(template.len() + q.len());
    let mut rest = template;
    let mut used = false;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let close = rest[open..].find('}')? + open;
        let inner = &rest[open + 1..close];
        rest = &rest[close + 1..];
        if let Some(vars) = inner.strip_prefix(['?', '&']) {
            // RFC 6570 form expansion: only the search variable is given a value.
            let name = vars
                .split(',')
                .map(|v| v.trim_end_matches('*'))
                .find(|v| matches!(*v, "query" | "q" | "searchTerms" | "search"))?;
            out.push(if inner.starts_with('?') && !out.contains('?') {
                '?'
            } else {
                '&'
            });
            out.push_str(&format!("{name}={q}"));
            used = true;
            continue;
        }
        let name = inner.trim_end_matches('?');
        let name = name.rsplit(':').next().unwrap_or(name);
        match name {
            "searchTerms" | "query" => {
                out.push_str(&q);
                used = true;
            }
            "startPage" | "startIndex" => out.push('1'),
            "count" => out.push_str("50"),
            "language" => out.push('*'),
            "inputEncoding" | "outputEncoding" => out.push_str("UTF-8"),
            _ => {}
        }
    }
    out.push_str(rest);
    (used && Url::parse(&out).is_some()).then_some(out)
}

/// The search template of an OpenSearch description document: the one for catalogs when
/// there are several.
pub fn opensearch_template(body: &str, base: &str) -> Option<String> {
    let root = xml::parse_xml(body)?;
    let base = Url::parse(base);
    let mut best: Option<(u8, String)> = None;
    for u in kids(&root, "url") {
        let mime = u.attr("type").unwrap_or("").to_ascii_lowercase();
        let Some(t) = u.attr("template").filter(|t| t.contains("{searchTerms")) else {
            continue;
        };
        let rank = if mime.contains("opds-catalog") {
            0
        } else if mime.contains("atom+xml") {
            1
        } else if mime.contains("opds+json") {
            2
        } else {
            continue;
        };
        if best.as_ref().is_none_or(|b| rank < b.0) {
            let at = t.find('{').unwrap_or(t.len());
            let head = match (&base, Url::parse(&t[..at])) {
                (_, Some(_)) => t[..at].to_string(),
                (Some(b), None) => b.join(&t[..at]).map(|u| u.to_string())?,
                _ => continue,
            };
            best = Some((rank, format!("{head}{}", &t[at..])));
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://books.example/opds/new?page=1";

    #[test]
    fn formats_by_type_and_by_address() {
        assert_eq!(
            Format::of("application/epub+zip", "https://x/1"),
            Some(Format::Epub)
        );
        assert_eq!(
            Format::of("Application/PDF; charset=binary", "https://x/1"),
            Some(Format::Pdf)
        );
        assert_eq!(
            Format::of("application/octet-stream", "https://x/a/Book.FB2.zip?x=1"),
            Some(Format::Fbz)
        );
        assert_eq!(
            Format::of("", "https://x/get/book.azw3"),
            Some(Format::Azw3)
        );
        assert_eq!(Format::of("text/html", "https://x/buy"), None);
        assert_eq!(Format::of("application/zip", "https://x/a.zip"), None);
        assert_eq!(Format::Fbz.ext(), "fb2.zip");
    }

    #[test]
    fn a_shelf_and_a_book() {
        let xml = r#"<?xml version="1.0"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:dc="http://purl.org/dc/terms/" xmlns:opds="http://opds-spec.org/2010/catalog">
  <title>New &amp; noteworthy</title>
  <link rel="self" href="/opds/new" type="application/atom+xml;profile=opds-catalog;kind=acquisition"/>
  <link rel="next" href="?page=2" type="application/atom+xml;profile=opds-catalog;kind=acquisition"/>
  <link rel="search" href="/opds/search.xml" type="application/opensearchdescription+xml"/>
  <entry>
    <title>Popular</title><id>urn:x:popular</id>
    <content type="text">The most read</content>
    <link rel="subsection" href="popular" type="application/atom+xml;profile=opds-catalog;kind=acquisition"/>
  </entry>
  <entry>
    <title>Moby-Dick</title><id>urn:x:2701</id>
    <author><name>Herman Melville</name><uri>https://x/m</uri></author>
    <dc:language>en</dc:language><dc:issued>1851-10-18T00:00:00Z</dc:issued>
    <category term="sea" label="Sea stories"/><category term="whales"/>
    <summary type="html">&lt;p&gt;Call me &lt;i&gt;Ishmael&lt;/i&gt;.&lt;/p&gt;&lt;p&gt;Caf&amp;eacute;&lt;/p&gt;</summary>
    <link rel="http://opds-spec.org/image" href="/covers/2701.jpg" type="image/jpeg"/>
    <link rel="http://opds-spec.org/image/thumbnail" href="/covers/2701.t.jpg" type="image/jpeg"/>
    <link rel="http://opds-spec.org/acquisition/open-access" href="/get/2701.pdf" type="application/pdf"/>
    <link rel="http://opds-spec.org/acquisition" href="/get/2701.epub" type="application/epub+zip" title="EPUB3 with images"/>
    <link rel="http://opds-spec.org/acquisition/buy" href="/buy/2701" type="text/html"/>
    <link rel="related" href="/opds/author/9" type="application/atom+xml" title="More by Herman Melville"/>
    <link rel="alternate" href="/opds/book/2701" type="application/atom+xml;type=entry;profile=opds-catalog"/>
  </entry>
</feed>"#;
        let f = parse(xml, BASE).unwrap();
        assert_eq!(f.title, "New & noteworthy");
        assert_eq!(
            f.next.as_deref(),
            Some("https://books.example/opds/new?page=2")
        );
        assert_eq!(
            f.search,
            Some(Search::Description(
                "https://books.example/opds/search.xml".into()
            ))
        );
        assert_eq!(f.entries.len(), 2);
        let shelf = &f.entries[0];
        assert!(!shelf.is_book());
        assert_eq!(
            shelf.nav.as_deref(),
            Some("https://books.example/opds/popular")
        );
        assert_eq!(shelf.summary, "The most read");
        let b = &f.entries[1];
        assert!(b.is_book());
        assert_eq!(b.author_line(), "Herman Melville");
        assert_eq!(b.summary, "Call me Ishmael.\nCafé");
        assert_eq!(
            (b.language.as_str(), b.published.as_str()),
            ("en", "1851-10-18")
        );
        assert_eq!(b.categories, ["Sea stories", "whales"]);
        assert_eq!(b.picture(), "https://books.example/covers/2701.t.jpg");
        assert_eq!(
            b.files
                .iter()
                .map(|f| (f.format, f.href.as_str()))
                .collect::<Vec<_>>(),
            [
                (Format::Epub, "https://books.example/get/2701.epub"),
                (Format::Pdf, "https://books.example/get/2701.pdf")
            ]
        );
        assert_eq!(b.files[0].label(), "EPUB3 with images");
        assert_eq!(b.files[1].label(), "PDF");
        assert!(!b.locked, "there are free files");
        assert_eq!(
            b.related,
            [(
                "More by Herman Melville".to_string(),
                "https://books.example/opds/author/9".to_string()
            )]
        );
    }

    #[test]
    fn a_book_only_for_sale_is_locked() {
        let xml = r#"<feed><title>Shop</title><entry><title>Paid</title>
            <link rel="http://opds-spec.org/acquisition/buy" href="/buy/1" type="text/html"/></entry></feed>"#;
        let f = parse(xml, BASE).unwrap();
        assert!(f.entries[0].is_book() && f.entries[0].locked && f.entries[0].files.is_empty());
    }

    #[test]
    fn a_web_page_is_not_a_catalog() {
        assert_eq!(
            parse("<!DOCTYPE html><html><body>Sign in</body></html>", BASE),
            Err(NotOpds::Html)
        );
        assert_eq!(parse("<rss><channel/></rss>", BASE), Err(NotOpds::Other));
        assert_eq!(parse("", BASE), Err(NotOpds::Other));
        assert_eq!(parse("{\"error\":1}", BASE), Err(NotOpds::Other));
    }

    #[test]
    fn opds2_json() {
        let json = r#"{
          "metadata": {"title": "Library"},
          "links": [{"rel": "self", "href": "/opds2"}, {"rel": ["next"], "href": "/opds2?page=2"},
                    {"rel": "search", "href": "/opds2/search{?query,title}", "type": "application/opds+json", "templated": true}],
          "navigation": [{"href": "/opds2/new", "title": "New", "type": "application/opds+json"}],
          "publications": [{
            "metadata": {"title": "Emma", "author": [{"name": "Jane Austen"}], "language": "en", "published": "1815-12-23", "subject": ["Fiction", {"name": "Classics"}], "description": "<p>Handsome, clever, and rich.</p>"},
            "links": [{"rel": "http://opds-spec.org/acquisition/open-access", "href": "/get/emma.epub", "type": "application/epub+zip"},
                      {"rel": "http://opds-spec.org/acquisition/borrow", "href": "/borrow/emma", "type": "application/vnd.adobe.adept+xml"}],
            "images": [{"href": "/c/emma-big.jpg", "width": 1400}, {"href": "/c/emma.jpg", "width": 300}]
          }],
          "groups": [{"metadata": {"title": "Staff picks"}, "links": [{"rel": "self", "href": "/opds2/picks", "type": "application/opds+json"}], "publications": []}]
        }"#;
        let f = parse(json, "https://lib.example/opds2").unwrap();
        assert_eq!(f.title, "Library");
        assert_eq!(f.next.as_deref(), Some("https://lib.example/opds2?page=2"));
        assert_eq!(
            f.search,
            Some(Search::Template(
                "https://lib.example/opds2/search{?query,title}".into()
            ))
        );
        assert_eq!(
            f.entries
                .iter()
                .map(|e| e.title.as_str())
                .collect::<Vec<_>>(),
            ["New", "Emma", "Staff picks"]
        );
        let b = &f.entries[1];
        assert_eq!(
            (
                b.author_line().as_str(),
                b.summary.as_str(),
                b.cover.as_str()
            ),
            (
                "Jane Austen",
                "Handsome, clever, and rich.",
                "https://lib.example/c/emma.jpg"
            )
        );
        assert_eq!(b.categories, ["Fiction", "Classics"]);
        assert_eq!(b.files.len(), 1);
        assert_eq!(
            f.entries[2].nav.as_deref(),
            Some("https://lib.example/opds2/picks")
        );
    }

    #[test]
    fn search_addresses() {
        assert_eq!(
            search_url(
                "https://x.org/s?q={searchTerms}&p={startPage?}&l={language?}",
                "moby dick & co"
            )
            .as_deref(),
            Some("https://x.org/s?q=moby%20dick%20%26%20co&p=1&l=*")
        );
        assert_eq!(
            search_url("https://x.org/search/{searchTerms}", "é").as_deref(),
            Some("https://x.org/search/%C3%A9")
        );
        assert_eq!(
            search_url("https://x.org/s{?query,title}", "a b").as_deref(),
            Some("https://x.org/s?query=a%20b")
        );
        assert_eq!(
            search_url("https://x.org/s?x=1{&query}", "a").as_deref(),
            Some("https://x.org/s?x=1&query=a")
        );
        assert_eq!(
            search_url("https://x.org/s?q={opds:searchTerms}", "a").as_deref(),
            Some("https://x.org/s?q=a")
        );
        assert_eq!(
            search_url("https://x.org/s", "a"),
            None,
            "nowhere to put the terms"
        );
        assert_eq!(search_url("https://x.org/s?q={searchTerms", "a"), None);
    }

    #[test]
    fn opensearch_description() {
        let doc = r#"<OpenSearchDescription xmlns="http://a9.com/-/spec/opensearch/1.1/">
            <ShortName>x</ShortName>
            <Url type="text/html" template="https://x.org/search?q={searchTerms}"/>
            <Url type="application/atom+xml" template="/opds/search?q={searchTerms}"/>
            <Url type="application/atom+xml;profile=opds-catalog" template="https://x.org/opds/find/{searchTerms}"/>
        </OpenSearchDescription>"#;
        assert_eq!(
            opensearch_template(doc, "https://x.org/opds/osd.xml").as_deref(),
            Some("https://x.org/opds/find/{searchTerms}")
        );
        let rel = r#"<OpenSearchDescription><Url type="application/atom+xml" template="search?q={searchTerms}"/></OpenSearchDescription>"#;
        assert_eq!(
            opensearch_template(rel, "https://x.org/opds/osd.xml").as_deref(),
            Some("https://x.org/opds/search?q={searchTerms}")
        );
        assert_eq!(opensearch_template("<html/>", "https://x.org/"), None);
    }

    #[test]
    fn a_search_template_in_the_feed_itself() {
        let xml = r#"<feed><title>T</title><link rel="search" type="application/atom+xml" href="/opds/search/{searchTerms}"/>
            <link rel="search" href="/osd.xml" type="application/opensearchdescription+xml"/></feed>"#;
        assert_eq!(
            parse(xml, BASE).unwrap().search,
            Some(Search::Template(
                "https://books.example/opds/search/{searchTerms}".into()
            ))
        );
    }

    #[test]
    fn plain_text_of_html() {
        assert_eq!(
            plain("One<br/>two <b>bold</b>\n\n<ul><li>a</li><li>b</li></ul>"),
            "One\ntwo bold\na\nb"
        );
        assert_eq!(plain("Tom &amp; Jerry"), "Tom & Jerry");
    }
}
